//! API models. Shapes follow docs/openapi.yaml (camelCase JSON). Stored rows embed these shapes plus key attributes.
use crate::error::{ApiError, ApiResult};
use crate::store::Row;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Health {
    pub status: String,
    pub version: String,
}

impl Health {
    pub fn ok() -> Self {
        Self {
            status: "ok".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    #[default]
    Viewer,
    Editor,
    Owner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Summary,
    Lists,
    Lodging,
    Legs,
    Days,
    Skipped,
    BriefingTransit,
    BriefingAirport,
    BriefingCrime,
    BriefingPlugs,
    BriefingWeather,
    BriefingCustoms,
    BriefingLaws,
    BriefingHolidays,
    BriefingDish,
}

impl Section {
    /// The briefing section key a briefing share section shows, or None for the other sections.
    pub fn briefing_key(self) -> Option<&'static str> {
        Some(match self {
            Section::BriefingTransit => "transit",
            Section::BriefingAirport => "airport",
            Section::BriefingCrime => "crime",
            Section::BriefingPlugs => "plugs",
            Section::BriefingWeather => "weather",
            Section::BriefingCustoms => "customs",
            Section::BriefingLaws => "laws",
            Section::BriefingHolidays => "holidays",
            Section::BriefingDish => "dish",
            _ => return None,
        })
    }

    /// Reads a stored `sections` list. Values this build does not know (such as the removed `destinations`) are dropped.
    pub fn read_list(v: &Value) -> Vec<Section> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| serde_json::from_value(x.clone()).ok())
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ItemCategory {
    Place,
    Activity,
    FoodDrink,
    Transit,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ItemStatus {
    #[default]
    Idea,
    Planned,
    Booked,
    Skipped,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LegMode {
    Flight,
    Train,
    Ferry,
    Bus,
    Car,
    #[default]
    Other,
}

macro_rules! opt {
    ($($(#[$m:meta])* pub struct $n:ident { $($(#[$fm:meta])* pub $f:ident : $t:ty),* $(,)? })*) => {$(
        $(#[$m])*
        #[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
        #[serde(rename_all = "camelCase")]
        pub struct $n { $($(#[$fm])* pub $f: $t),* }
    )*};
}

opt! {
    pub struct User {
        pub id: String,
        pub email: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub display_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub home_country: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub home_currency: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub home_city_id: Option<String>,
        /// Read only: resolved from `home_city_id` on output. Never stored.
        #[serde(default, skip_serializing_if = "Option::is_none")] pub home_city: Option<HomeCity>,
        /// Read only: set on output. Never stored.
        #[serde(default, skip_serializing_if = "Option::is_none")] pub needs_home_city: Option<bool>,
        /// Stored only: the uploaded picture as a `data:image/jpeg;base64,` URL. Output carries `picture_url`.
        #[serde(default, skip_serializing_if = "Option::is_none")] pub picture_data: Option<String>,
        /// Stored only: the https picture URL of the Google account, from the sign-in claims.
        #[serde(default, skip_serializing_if = "Option::is_none")] pub google_picture: Option<String>,
        /// Read only: the uploaded picture, else the Google picture. Never stored.
        #[serde(default, skip_serializing_if = "Option::is_none")] pub picture_url: Option<String>,
        /// Read only: true when `picture_url` is an upload. Never stored.
        #[serde(default, skip_serializing_if = "Option::is_none")] pub picture_custom: Option<bool>,
    }
    pub struct HomeCity {
        pub city_id: String,
        pub name: String,
        pub country: String,
        pub country_name: String,
        pub timezone: String,
    }
    pub struct Trip {
        pub id: String,
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub start_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub end_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub description: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub cover_colors: Option<Vec<String>>,
        pub version: u64,
        pub private: bool,
        pub role: Role,
        pub owner_id: String,
        pub created_at: String,
        pub updated_at: String,
    }
    pub struct TripSummary {
        pub id: String,
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub start_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub end_date: Option<String>,
        pub role: Role,
        pub private: bool,
        #[serde(default)] pub cities: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub cover_colors: Option<Vec<String>>,

    }
    pub struct Stop {
        pub id: String,
        pub version: u64,
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub country: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub timezone: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub arrival_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub departure_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub rank: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub city_id: Option<String>,
        /// Read only, set by GET /trips/{id} for stops in a country other than the viewer's home country. Never stored.
        #[serde(default, skip_serializing_if = "Option::is_none")] pub advisory_url: Option<String>,
    }
    pub struct Item {
        pub id: String,
        pub version: u64,
        pub stop_id: String,
        pub title: String,
        #[serde(default)] pub category: ItemCategory,
        #[serde(default)] pub status: ItemStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub address: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub skip_reason: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub parent_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub rank: Option<String>,
    }
    pub struct Lodging {
        pub id: String,
        pub version: u64,
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub stop_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub address: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub check_in_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub check_in_time: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub check_out_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub check_out_time: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub confirmation: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
    }
    pub struct Place {
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub city_id: Option<String>,
    }
    pub struct Leg {
        pub id: String,
        pub version: u64,
        #[serde(default)] pub mode: LegMode,
        /// Where the leg starts: a picked city (`cityId`) or free text. Old rows get it from `fromName` and `fromStopId` on read.
        #[serde(default, skip_serializing_if = "Option::is_none")] pub from: Option<Place>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub to: Option<Place>,
        /// Legacy, kept in step with `from` and `to` for old clients.
        #[serde(default, skip_serializing_if = "Option::is_none")] pub from_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub to_name: Option<String>,
        /// The trip stop that `from` / `to` match (by `cityId` or name). Read only for new clients.
        #[serde(default, skip_serializing_if = "Option::is_none")] pub from_stop_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub to_stop_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub depart_at: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub depart_tz: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub arrive_at: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub arrive_tz: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub carrier: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub number: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub confirmation: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
    }
    pub struct Day {
        pub date: String,
        pub version: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub note: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub stop_id: Option<String>,
        #[serde(default)] pub entries: Vec<DayEntry>,
    }
    pub struct DayEntry {
        pub id: String,
        pub version: u64,
        pub title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub time: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub duration_min: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub item_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub leg_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub rank: Option<String>,
    }
    pub struct Member {
        pub id: String,
        pub status: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub user_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub email: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub display_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub picture_url: Option<String>,
        pub role: Role,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub joined_at: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub trip_id: Option<String>,
    }
    pub struct TripDetail {
        #[serde(flatten)] pub trip: Trip,
        pub members: Vec<Member>,
        pub stops: Vec<Stop>,
        pub items: Vec<Item>,
        pub lodgings: Vec<Lodging>,
        pub legs: Vec<Leg>,
        pub days: Vec<Day>,
    }
    pub struct Companion {
        pub id: String,
        pub email: String,
        pub status: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub added_at: Option<String>,
    }
    pub struct CompanionAdded {
        pub id: String,
        pub email: String,
        pub status: String,
    }
    pub struct AddedBy {
        pub owner_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub display_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub picture_url: Option<String>,
    }
    pub struct Invite {
        pub id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub token: Option<String>,
        pub email: String,
        pub role: Role,
        pub expires_at: String,
    }
    /// Link metadata. The token is never part of it: it is returned only by `createShareLink` (`ShareLinkCreated`).
    pub struct ShareLink {
        pub id: String,
        /// Last 4 characters of the token, to tell links apart.
        pub hint: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub label: Option<String>,
        pub sections: Vec<Section>,
        pub expires_at: Option<String>,
        pub created_at: String,
    }
    pub struct ShareLinkCreated {
        pub id: String,
        pub token: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub url: Option<String>,
        pub hint: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub label: Option<String>,
        pub sections: Vec<Section>,
        pub expires_at: Option<String>,
        pub created_at: String,
    }
    pub struct CitySuggestion {
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub ascii_name: Option<String>,
        pub country: String,
        pub country_name: String,
        pub timezone: String,
        pub population: u64,
        pub city_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub state_or_province: Option<String>,
    }
    pub struct CountryMeta {
        pub code: String,
        pub name: String,
        pub currencies: Vec<String>,
        pub timezones: Vec<String>,
    }
    // ---- destinations
    pub struct FxRate {
        pub base: String,
        pub quote: String,
        pub rate: f64,
        pub as_of: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub source: Option<String>,
    }
    pub struct CardAcceptance {
        #[serde(default, skip_serializing_if = "Option::is_none")] pub visa: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub mastercard: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub amex: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
    }
    pub struct PaymentSource {
        pub url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub title: Option<String>,
    }
    pub struct PaymentInfo {
        /// pending | ready | failed
        #[serde(default)] pub status: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub cash_usage: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub card_acceptance: Option<CardAcceptance>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub tips: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub sources: Option<Vec<PaymentSource>>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub researched_at: Option<String>,
    }
    pub struct DestinationInfo {
        pub country: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub country_name: Option<String>,
        pub currency: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub fx: Option<FxRate>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub payments: Option<PaymentInfo>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub advisory_url: Option<String>,
    }
    // ---- briefing
    pub struct BriefingSection {
        /// pending | complete | failed
        pub status: String,
        /// research | dataset | static
        pub origin: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub researched_at: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub stale: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub check_official_sources: Option<bool>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")] pub sources: Vec<PaymentSource>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub failure_reason: Option<String>,
        /// Section data, typed by the research crate's validators (see openapi `<Name>Data`).
        #[serde(default, skip_serializing_if = "Option::is_none")] pub data: Option<Value>,
    }
    pub struct BriefingSections {
        pub money: BriefingSection,
        pub transit: BriefingSection,
        pub airport: BriefingSection,
        pub crime: BriefingSection,
        pub plugs: BriefingSection,
        pub weather: BriefingSection,
        pub customs: BriefingSection,
        pub laws: BriefingSection,
        pub holidays: BriefingSection,
        pub dish: BriefingSection,
    }
    pub struct Language {
        pub name: String,
        pub code: String,
    }
    pub struct FlagInfo {
        pub path: String,
        pub license: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub author: Option<String>,
        pub source_url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub attribution_required: Option<bool>,
    }
    pub struct BriefingHeader {
        #[serde(default, skip_serializing_if = "Option::is_none")] pub city_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub city_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub state_or_province: Option<String>,
        pub country: String,
        pub country_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub language: Option<Language>,
        pub currency: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub fx: Option<FxRate>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub timezone: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub home_timezone: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub hours_from_home: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub hours_from_home_at_departure: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub flag_emoji: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub flag: Option<FlagInfo>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub advisory_url: Option<String>,
    }
    pub struct CityBriefing {
        pub stop_id: String,
        pub needs_city: bool,
        pub needs_home_city: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub header: Option<BriefingHeader>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub sections: Option<BriefingSections>,
    }
    pub struct ResearchJobStatus {
        pub section: String,
        pub scope_key: String,
        /// queued | already_running
        pub status: String,
    }
    // ---- today
    pub struct TodayView {
        pub date: String,
        pub state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub day_number: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub stop: Option<Stop>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub lodging: Option<Lodging>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub day: Option<Day>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub legs: Option<Vec<Leg>>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub destination: Option<DestinationInfo>,
    }
    // ---- shared (dedicated types: no versions, no user ids, no confirmation)
    pub struct SharedStop {
        pub id: String,
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub country: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub timezone: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub arrival_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub departure_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub rank: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
    }
    pub struct SharedItem {
        pub id: String,
        pub stop_id: String,
        pub title: String,
        pub category: ItemCategory,
        pub status: ItemStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub address: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub skip_reason: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub parent_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub rank: Option<String>,
    }
    pub struct SharedLodging {
        pub id: String,
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub stop_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub address: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub check_in_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub check_in_time: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub check_out_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub check_out_time: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
    }
    pub struct SharedLeg {
        pub id: String,
        pub mode: LegMode,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub from: Option<Place>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub to: Option<Place>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub from_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub to_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub from_stop_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub to_stop_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub depart_at: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub depart_tz: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub arrive_at: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub arrive_tz: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub carrier: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub number: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
    }
    pub struct SharedDayEntry {
        pub id: String,
        pub title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub time: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub duration_min: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub notes: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub item_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub leg_id: Option<String>,
    }
    pub struct SharedDay {
        pub date: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub note: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub stop_id: Option<String>,
        pub entries: Vec<SharedDayEntry>,
    }
    pub struct SharedTodayView {
        pub date: String,
        pub state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub day_number: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub stop: Option<SharedStop>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub lodging: Option<SharedLodging>,
        pub day: SharedDay,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub legs: Option<Vec<SharedLeg>>,
    }
    /// One stop's briefing for a share link: only the sections the link includes, no header (it holds owner-specific data).
    pub struct SharedBriefing {
        pub stop_id: String,
        pub needs_city: bool,
        pub sections: std::collections::BTreeMap<String, BriefingSection>,
    }
    pub struct SharedTrip {
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub start_date: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub end_date: Option<String>,
        pub sections: Vec<Section>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub cover_colors: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub stops: Option<Vec<SharedStop>>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub items: Option<Vec<SharedItem>>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub lodgings: Option<Vec<SharedLodging>>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub legs: Option<Vec<SharedLeg>>,
        #[serde(default, skip_serializing_if = "Option::is_none")] pub days: Option<Vec<SharedDay>>,
    }
}

// ---------------------------------------------------------------------------------------------
// Rows

pub fn row_of<T: Serialize>(v: &T, pk: &str, sk: &str) -> Row {
    let mut m = match serde_json::to_value(v) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    m.insert("PK".into(), pk.into());
    m.insert("SK".into(), sk.into());
    m
}

pub fn from_row<T: DeserializeOwned>(r: &Row) -> ApiResult<T> {
    serde_json::from_value(Value::Object(r.clone()))
        .map_err(|e| ApiError::Internal(format!("bad row: {e}")))
}

/// Builds or merges an entity from a JSON body. `base` is the current state (or the defaults of a new entity).
/// Only `allowed` keys are taken from the patch. `""` and `null` clear a field. The result must deserialize into `T`.
pub fn merge<T: DeserializeOwned>(
    base: &Map<String, Value>,
    patch: &Map<String, Value>,
    allowed: &[&str],
) -> ApiResult<T> {
    let mut out = base.clone();
    for (k, v) in patch {
        if !allowed.contains(&k.as_str()) {
            continue;
        }
        match v {
            Value::Null => {
                out.remove(k);
            }
            Value::String(x) if x.is_empty() => {
                out.remove(k);
            }
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    serde_json::from_value(Value::Object(out))
        .map_err(|e| ApiError::bad(format!("invalid body: {e}")))
}

pub const STOP_FIELDS: &[&str] = &[
    "name",
    "country",
    "timezone",
    "arrivalDate",
    "departureDate",
    "rank",
    "notes",
    "cityId",
];
pub const ITEM_FIELDS: &[&str] = &[
    "title",
    "category",
    "status",
    "notes",
    "url",
    "address",
    "skipReason",
    "parentId",
    "rank",
];
pub const LODGING_FIELDS: &[&str] = &[
    "name",
    "stopId",
    "address",
    "checkInDate",
    "checkInTime",
    "checkOutDate",
    "checkOutTime",
    "confirmation",
    "url",
    "notes",
];
pub const LEG_FIELDS: &[&str] = &[
    "mode",
    "from",
    "to",
    "fromName",
    "toName",
    "fromStopId",
    "toStopId",
    "departAt",
    "departTz",
    "arriveAt",
    "arriveTz",
    "carrier",
    "number",
    "confirmation",
    "notes",
];
pub const ENTRY_FIELDS: &[&str] = &[
    "time",
    "durationMin",
    "title",
    "notes",
    "url",
    "itemId",
    "legId",
    "rank",
];
pub const DAY_FIELDS: &[&str] = &["title", "note"];
