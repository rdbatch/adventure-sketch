//! The shared research pool behind the destination briefing (DESIGN 8a).
//! A result is keyed by section and scope (ISO2 for country sections, `<ISO2>-<geonameId>` for city
//! sections, plus the year for holidays). The policy (one-year TTL, failure cool-down) lives in the
//! domain (`svc::briefing`); implementations only read results and job status, and start jobs with
//! a per-key lock so one key never has two jobs in flight.
use crate::models::PaymentSource;
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;

/// A result older than this is stale: served, with a refresh started.
pub const RESULT_TTL_DAYS: i64 = 365;
/// A failed key is not retried before this many minutes have passed. The wait doubles with each
/// failure in a row (30 min, 1 h, 2 h, ...) up to `FAILED_COOLDOWN_MAX_MIN`, so a section that keeps
/// failing cannot keep spending searches on every page view.
pub const FAILED_COOLDOWN_MIN: i64 = 30;
pub const FAILED_COOLDOWN_MAX_MIN: i64 = 24 * 60;
/// No dataset covers the key (for example holidays of a country Nager.Date lacks): retry weekly.
pub const NO_DATA_COOLDOWN_MIN: i64 = 7 * 24 * 60;

/// Cool-down after `failures` failures in a row with `reason`.
pub fn cooldown(failures: u32, reason: &str) -> Duration {
    if reason == "no_data" {
        return Duration::minutes(NO_DATA_COOLDOWN_MIN);
    }
    let k = failures.clamp(1, 7) - 1;
    Duration::minutes((FAILED_COOLDOWN_MIN << k).min(FAILED_COOLDOWN_MAX_MIN))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SectionKey {
    Money,
    Transit,
    Airport,
    Crime,
    Plugs,
    Weather,
    Customs,
    Laws,
    Holidays,
    Dish,
}

impl SectionKey {
    pub const ALL: [SectionKey; 10] = [
        Self::Money,
        Self::Transit,
        Self::Airport,
        Self::Crime,
        Self::Plugs,
        Self::Weather,
        Self::Customs,
        Self::Laws,
        Self::Holidays,
        Self::Dish,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Money => "money",
            Self::Transit => "transit",
            Self::Airport => "airport",
            Self::Crime => "crime",
            Self::Plugs => "plugs",
            Self::Weather => "weather",
            Self::Customs => "customs",
            Self::Laws => "laws",
            Self::Holidays => "holidays",
            Self::Dish => "dish",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
    /// City sections are keyed by city id, the rest by country.
    pub fn is_city(self) -> bool {
        matches!(
            self,
            Self::Transit | Self::Airport | Self::Crime | Self::Weather | Self::Dish
        )
    }
    /// Text that compares with or advises for the traveller's home country (money, customs, laws).
    /// These results are keyed by (country, home country); all others by place only.
    pub fn depends_on_origin(self) -> bool {
        matches!(self, Self::Money | Self::Customs | Self::Laws)
    }
    /// Plugs come from a static table and are never stored in the pool.
    pub fn is_pooled(self) -> bool {
        self != Self::Plugs
    }
    /// research = AI with web search; dataset = a public data source.
    pub fn origin(self) -> &'static str {
        match self {
            Self::Plugs => "static",
            Self::Holidays => "dataset",
            _ => "research",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResearchKey {
    pub section: SectionKey,
    /// ISO2 for country sections, city id for city sections.
    pub scope: String,
    /// Only for holidays.
    pub year: Option<i32>,
    /// ISO2 of the viewer's home country, only for sections that depend on origin. `None` is the
    /// neutral variant (viewer has no home country). Never set for the other sections, so those
    /// results stay shared by every traveller.
    pub home: Option<String>,
}

impl ResearchKey {
    pub fn new(section: SectionKey, scope: &str, year: Option<i32>) -> Self {
        Self {
            section,
            scope: scope.to_string(),
            year: if section == SectionKey::Holidays {
                year
            } else {
                None
            },
            home: None,
        }
    }
    /// The variant for a viewer's home country; no effect on sections that do not depend on origin.
    pub fn with_home(mut self, home: Option<&str>) -> Self {
        if self.section.depends_on_origin() {
            self.home = home.map(str::to_string);
        }
        self
    }
    /// Object key in the research bucket, also the id of the job.
    pub fn object_key(&self) -> String {
        let level = if self.section.is_city() {
            "city"
        } else {
            "country"
        };
        match self.year {
            Some(y) => format!("research/{level}/{}/holidays-{y}.json", self.scope),
            None if self.section.depends_on_origin() => format!(
                "research/{level}/{}/{}@{}.json",
                self.scope,
                self.section.as_str(),
                self.home.as_deref().unwrap_or("neutral")
            ),
            None => format!(
                "research/{level}/{}/{}.json",
                self.scope,
                self.section.as_str()
            ),
        }
    }
    /// A key from operator input: the scope must match the section level.
    pub fn parse(section: &str, scope: &str, year: Option<i32>) -> Option<Self> {
        let section = SectionKey::parse(section).filter(|s| s.is_pooled())?;
        let ok = if section.is_city() {
            crate::cities::by_id(scope).is_some()
        } else {
            crate::countries::is_valid(scope)
        };
        if !ok || (section == SectionKey::Holidays) != year.is_some() {
            return None;
        }
        Some(Self::new(section, scope, year))
    }
}

/// One stored result (the JSON file in the bucket).
#[derive(Debug, Clone, PartialEq)]
pub struct CachedResult {
    pub data: Value,
    pub researched_at: DateTime<Utc>,
    pub sources: Vec<PaymentSource>,
}

/// Job status of a key (a small status row; content never lives there).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum JobState {
    #[default]
    Idle,
    Running {
        lock_until: DateTime<Utc>,
    },
    Failed {
        at: DateTime<Utc>,
        reason: String,
        /// Failures in a row (1 for the first).
        failures: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct KeyState {
    /// `None` when missing or invalidated by an operator.
    pub result: Option<CachedResult>,
    pub job: JobState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartOutcome {
    Queued,
    AlreadyRunning,
    /// The daily search budget is used up.
    Capped,
}

#[async_trait]
pub trait ResearchPool: Send + Sync {
    /// Results and job status for each key, in order. Never waits for research.
    async fn get(&self, keys: &[ResearchKey]) -> Vec<KeyState>;
    /// Starts a job unless one is running for the key (the lock is taken here, atomically).
    async fn start(&self, key: &ResearchKey) -> Result<StartOutcome, String>;
    /// Operator: stop serving the stored result for the key.
    async fn invalidate(&self, key: &ResearchKey) -> Result<(), String>;
}

/// What the domain does with a key state at `now`.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// Show the data; `stale` when a refresh is (being) started.
    Serve {
        stale: bool,
        start: bool,
    },
    Pending {
        start: bool,
    },
    Failed {
        reason: String,
    },
}

pub fn decide(st: &KeyState, now: DateTime<Utc>) -> Decision {
    let running = matches!(st.job, JobState::Running { lock_until } if lock_until > now);
    let cooling = matches!(&st.job, JobState::Failed { at, reason, failures } if now - *at < cooldown(*failures, reason));
    let can_start = !running && !cooling;
    match &st.result {
        Some(r) if now - r.researched_at < Duration::days(RESULT_TTL_DAYS) => Decision::Serve {
            stale: false,
            start: false,
        },
        Some(_) => Decision::Serve {
            stale: true,
            start: can_start,
        },
        None if running => Decision::Pending { start: false },
        None if cooling => match &st.job {
            JobState::Failed { reason, .. } => Decision::Failed {
                reason: reason.clone(),
            },
            _ => Decision::Pending { start: false },
        },
        None => Decision::Pending { start: true },
    }
}

// ---------------------------------------------------------------------------------------------
// Stub

/// `RESEARCH_MODE=stub`: `start` stores canned data at once, so every section is complete on the
/// next read. Fixed data for Tokyo, Paris and Sao Paulo; generic data for any other key.
#[derive(Default)]
pub struct StubPool {
    results: Mutex<HashMap<ResearchKey, CachedResult>>,
    pub starts: Mutex<Vec<ResearchKey>>,
}

impl StubPool {
    pub fn new() -> Self {
        Self::default()
    }
    /// Test helper: put a result as if a job had written it.
    pub fn put(&self, key: ResearchKey, r: CachedResult) {
        self.results.lock().unwrap().insert(key, r);
    }
}

#[async_trait]
impl ResearchPool for StubPool {
    async fn get(&self, keys: &[ResearchKey]) -> Vec<KeyState> {
        let m = self.results.lock().unwrap();
        keys.iter()
            .map(|k| KeyState {
                result: m.get(k).cloned(),
                job: JobState::Idle,
            })
            .collect()
    }
    async fn start(&self, key: &ResearchKey) -> Result<StartOutcome, String> {
        self.starts.lock().unwrap().push(key.clone());
        self.results.lock().unwrap().insert(
            key.clone(),
            CachedResult {
                data: stub_data(key),
                researched_at: Utc::now(),
                sources: vec![PaymentSource {
                    url: "https://example.com/stub".into(),
                    title: Some("Stub source".into()),
                }],
            },
        );
        Ok(StartOutcome::Queued)
    }
    async fn invalidate(&self, key: &ResearchKey) -> Result<(), String> {
        self.results.lock().unwrap().remove(key);
        Ok(())
    }
}

/// Does nothing: every section stays pending. Used where no pool is configured.
pub struct NoopPool;

#[async_trait]
impl ResearchPool for NoopPool {
    async fn get(&self, keys: &[ResearchKey]) -> Vec<KeyState> {
        keys.iter().map(|_| KeyState::default()).collect()
    }
    async fn start(&self, _: &ResearchKey) -> Result<StartOutcome, String> {
        Ok(StartOutcome::AlreadyRunning)
    }
    async fn invalidate(&self, _: &ResearchKey) -> Result<(), String> {
        Ok(())
    }
}

const TOKYO: &str = "JP-1850147";
const PARIS: &str = "FR-2988507";
const SAO_PAULO: &str = "BR-3448439";

/// Canned data that matches the openapi `<Section>Data` schemas.
pub fn stub_data(key: &ResearchKey) -> Value {
    let city = key.scope.as_str();
    match key.section {
        SectionKey::Money => json!({
            "cashUsage": "Cash is useful for small shops and markets (stub data).",
            "cardAcceptance": {"visa": "widespread", "mastercard": "widespread", "amex": "common",
                "notes": "Stub data for local development."},
            "tips": "Tipping is not expected (stub data)."
        }),
        SectionKey::Transit => {
            let (name, mode) = match city {
                TOKYO => ("Tokyo Metro and Toei Subway", "metro"),
                PARIS => ("Paris Metro (RATP)", "metro"),
                SAO_PAULO => ("Sao Paulo Metro", "metro"),
                _ => ("City buses", "bus"),
            };
            json!({
                "summary": format!("{name} covers most sights (stub data)."),
                "services": [
                    {"mode": mode, "name": name, "hours": "05:00 to 00:30", "notes": "Busy at rush hour."},
                    {"mode": "taxi", "name": "Licensed taxis", "hours": "24 hours"}
                ],
                "farePayment": {"methods": ["contactless_card", "transit_card", "paper_ticket"],
                    "notes": "A rechargeable card is the easiest (stub data)."}
            })
        }
        SectionKey::Airport => match city {
            TOKYO => json!({
                "hasInternationalAirport": true,
                "airport": {"name": "Narita International Airport", "iataCode": "NRT", "distanceToCenterKm": 60},
                "options": [
                    {"mode": "rail", "description": "Narita Express to Tokyo Station (stub data).", "durationMinutes": 55},
                    {"mode": "bus", "description": "Limousine Bus to major hotels.", "durationMinutes": 90},
                    {"mode": "rental_car", "description": "Rental desks in the arrivals hall; city driving is slow."}
                ],
                "notes": "Haneda (HND) is closer to the centre."
            }),
            _ => json!({
                "hasInternationalAirport": city == PARIS || city == SAO_PAULO,
                "options": [
                    {"mode": "taxi", "description": "Taxis wait outside arrivals (stub data).", "durationMinutes": 45},
                    {"mode": "rental_car", "description": "Rental cars are available at the airport."}
                ],
                "notes": "Stub data."
            }),
        },
        SectionKey::Crime => json!({
            "summary": "Generally safe; usual care in crowds (stub data).",
            "areasToAvoid": [{"name": "Main station at night", "reason": "Pickpockets (stub data)."}],
            "pickpocketing": {"risk": "moderate", "hotspots": ["Metro", "Markets"], "tips": "Keep bags closed."},
            "scams": [{"name": "Petition scam", "description": "Someone asks you to sign, then asks for money."}]
        }),
        SectionKey::Weather => {
            let (hi, lo) = match city {
                TOKYO => (
                    [10, 10, 14, 19, 23, 26, 30, 31, 27, 22, 17, 12],
                    [1, 2, 5, 10, 15, 19, 23, 24, 21, 15, 9, 4],
                ),
                SAO_PAULO => (
                    [28, 29, 28, 26, 24, 23, 23, 24, 25, 26, 27, 28],
                    [19, 19, 18, 17, 14, 13, 12, 13, 14, 16, 17, 18],
                ),
                _ => (
                    [7, 8, 12, 16, 20, 23, 25, 25, 21, 16, 11, 8],
                    [3, 3, 5, 7, 11, 14, 16, 16, 13, 10, 6, 4],
                ),
            };
            let months: Vec<Value> = (0..12)
                .map(|i| json!({"month": i + 1, "avgHighC": hi[i], "avgLowC": lo[i], "rainyDays": 8 + (i % 4)}))
                .collect();
            json!({ "months": months })
        }
        SectionKey::Customs => json!({
            "summary": "Polite, reserved manners are valued (stub data).",
            "items": [
                {"topic": "Greetings", "advice": "A short bow or a handshake is fine."},
                {"topic": "Shoes", "advice": "Take shoes off in homes when asked."}
            ]
        }),
        SectionKey::Laws => json!({
            "summary": "Most laws are like home; a few differ (stub data).",
            "items": [
                {"topic": "Drugs", "advice": "Penalties are severe, even for small amounts.", "severity": "serious"},
                {"topic": "ID", "advice": "Carry your passport or a copy.", "severity": "important"}
            ]
        }),
        SectionKey::Holidays => {
            let y = key.year.unwrap_or(2027);
            json!({ "items": [
                {"date": format!("{y}-01-01"), "name": "New Year's Day", "scope": "national"},
                {"date": format!("{y}-05-01"), "name": "Labour Day", "scope": "national"},
                {"date": format!("{y}-12-25"), "name": "Christmas Day", "scope": "national"}
            ]})
        }
        SectionKey::Dish => {
            let (n, d) = match city {
                TOKYO => ("Sushi", "Raw fish on vinegared rice (stub data)."),
                PARIS => (
                    "Croissant",
                    "Buttery pastry, best fresh in the morning (stub data).",
                ),
                SAO_PAULO => ("Pastel", "Fried pastry with savoury fillings (stub data)."),
                _ => ("Local stew", "A slow-cooked local favourite (stub data)."),
            };
            json!({ "dishes": [{"name": n, "description": d}] })
        }
        SectionKey::Plugs => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn keys_map_to_object_paths() {
        let k = ResearchKey::new(SectionKey::Weather, "JP-1850147", Some(2027));
        assert_eq!(k.object_key(), "research/city/JP-1850147/weather.json");
        let k = ResearchKey::new(SectionKey::Holidays, "JP", Some(2027));
        assert_eq!(k.object_key(), "research/country/JP/holidays-2027.json");
        let money = ResearchKey::new(SectionKey::Money, "JP", None);
        assert_eq!(money.object_key(), "research/country/JP/money@neutral.json");
        assert_eq!(
            money.clone().with_home(Some("US")).object_key(),
            "research/country/JP/money@US.json"
        );
        assert_ne!(
            money.clone().with_home(Some("US")),
            money.with_home(Some("GB"))
        );
        // place-only sections ignore the home country: one shared key
        let dish = ResearchKey::new(SectionKey::Dish, "JP-1850147", None);
        assert_eq!(dish.clone().with_home(Some("US")), dish);
        let hol = ResearchKey::new(SectionKey::Holidays, "JP", Some(2027));
        assert_eq!(hol.clone().with_home(Some("US")), hol);
        assert!(ResearchKey::parse("weather", "JP", None).is_none());
        assert!(ResearchKey::parse("plugs", "JP", None).is_none());
        assert!(ResearchKey::parse("holidays", "JP", None).is_none());
        assert!(ResearchKey::parse("holidays", "JP", Some(2027)).is_some());
        assert!(ResearchKey::parse("dish", "JP-1850147", None).is_some());
        assert!(ResearchKey::parse("dish", "../x", None).is_none());
    }

    #[test]
    fn policy_ttl_and_cooldown() {
        let now = at("2027-06-01T00:00:00Z");
        let fresh = CachedResult {
            data: json!({}),
            researched_at: at("2027-01-01T00:00:00Z"),
            sources: vec![],
        };
        let old = CachedResult {
            researched_at: at("2026-05-01T00:00:00Z"),
            ..fresh.clone()
        };
        let st = |r: Option<&CachedResult>, job| KeyState {
            result: r.cloned(),
            job,
        };
        assert_eq!(
            decide(&st(Some(&fresh), JobState::Idle), now),
            Decision::Serve {
                stale: false,
                start: false
            }
        );
        assert_eq!(
            decide(&st(Some(&old), JobState::Idle), now),
            Decision::Serve {
                stale: true,
                start: true
            }
        );
        let running = JobState::Running {
            lock_until: at("2027-06-01T00:10:00Z"),
        };
        assert_eq!(
            decide(&st(Some(&old), running.clone()), now),
            Decision::Serve {
                stale: true,
                start: false
            }
        );
        assert_eq!(
            decide(&st(None, running), now),
            Decision::Pending { start: false }
        );
        let expired = JobState::Running {
            lock_until: at("2027-05-31T23:00:00Z"),
        };
        assert_eq!(
            decide(&st(None, expired), now),
            Decision::Pending { start: true }
        );
        let failed_recent = JobState::Failed {
            at: at("2027-05-31T23:50:00Z"),
            reason: "no_sources".into(),
            failures: 1,
        };
        assert_eq!(
            decide(&st(None, failed_recent), now),
            Decision::Failed {
                reason: "no_sources".into()
            }
        );
        let failed_old = JobState::Failed {
            at: at("2027-05-31T20:00:00Z"),
            reason: "no_sources".into(),
            failures: 1,
        };
        assert_eq!(
            decide(&st(None, failed_old.clone()), now),
            Decision::Pending { start: true }
        );
        // five failures in a row: 8 h wait, the last one 4 h ago is still cooling
        let mut many = failed_old.clone();
        if let JobState::Failed { failures, .. } = &mut many {
            *failures = 5;
        }
        assert!(matches!(
            decide(&st(None, many), now),
            Decision::Failed { .. }
        ));
        assert_eq!(cooldown(1, "x"), Duration::minutes(30));
        assert_eq!(cooldown(3, "x"), Duration::minutes(120));
        assert_eq!(cooldown(50, "x"), Duration::minutes(24 * 60));
        assert_eq!(cooldown(1, "no_data"), Duration::days(7));
        assert_eq!(
            decide(&st(None, JobState::Idle), now),
            Decision::Pending { start: true }
        );
    }
}
