//! The "today" view: which stop, lodging, day and legs apply right now (DESIGN 6).
use super::app::*;
use super::trips::Bundle;
use crate::error::ApiResult;
use crate::models::*;
use crate::validate::parse_date;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Tz;

pub struct TodayCalc {
    pub date: NaiveDate,
    pub stop: Option<Stop>,
    pub state: &'static str,
    pub day_number: Option<i64>,
}

/// `[arrival, departure)`. A stop without departure (or with departure <= arrival) covers its arrival day only.
fn span(s: &Stop) -> Option<(NaiveDate, NaiveDate)> {
    let a = parse_date(s.arrival_date.as_deref()?)?;
    let d = s
        .departure_date
        .as_deref()
        .and_then(parse_date)
        .unwrap_or(a);
    Some((a, d.max(a)))
}

/// Picks the stop holding `local(stop)`; on a tie the later stop wins (a travel day belongs to where you arrive).
/// A stop's departure day counts as its own only when no other stop holds that day.
fn pick<'a>(cands: &[&'a Stop], local: impl Fn(&Stop) -> NaiveDate) -> Option<&'a Stop> {
    let held = |closed: bool| {
        cands
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let (a, d) = span(s)?;
                let l = local(s);
                let inside = if closed {
                    d > a && l == d
                } else {
                    a <= l && l < d.max(a + Duration::days(1))
                };
                inside.then_some((a, i, *s))
            })
            .max_by_key(|(a, i, _)| (*a, *i))
            .map(|(_, _, s)| s)
    };
    held(false).or_else(|| held(true))
}

/// Stop that holds a calendar date (used to label days).
pub fn stop_for_date<'a>(stops: &'a [Stop], date: &str) -> Option<&'a Stop> {
    let d = parse_date(date)?;
    pick(&stops.iter().collect::<Vec<_>>(), |_| d)
}

/// `now` in UTC (or `date`). Candidates have arrival <= d+1 and departure >= d-1. Each candidate is judged on the
/// local date in its own zone (`tz` wins). No match: the UTC date (or `tz` date) and no stop.
pub fn compute_today(
    now: DateTime<Utc>,
    date: Option<NaiveDate>,
    tz: Option<Tz>,
    stops: &[Stop],
    trip_start: Option<NaiveDate>,
    trip_end: Option<NaiveDate>,
) -> TodayCalc {
    let utc_date = date.unwrap_or_else(|| now.date_naive());
    let local = |s: &Stop| -> NaiveDate {
        if let Some(d) = date {
            return d;
        }
        let z = tz
            .or_else(|| s.timezone.as_deref().and_then(|t| t.parse().ok()))
            .unwrap_or(Tz::UTC);
        now.with_timezone(&z).date_naive()
    };
    let cands: Vec<&Stop> = stops
        .iter()
        .filter(|s| {
            span(s).is_some_and(|(a, d)| {
                a <= utc_date + Duration::days(1) && d >= utc_date - Duration::days(1)
            })
        })
        .collect();
    let stop = pick(&cands, local);
    let d = match (stop, date, tz) {
        (Some(s), _, _) => local(s),
        (None, Some(d), _) => d,
        (None, None, Some(z)) => now.with_timezone(&z).date_naive(),
        (None, None, None) => utc_date,
    };
    let start = trip_start.or_else(|| stops.iter().filter_map(|s| span(s).map(|x| x.0)).min());
    let end = trip_end.or_else(|| stops.iter().filter_map(|s| span(s).map(|x| x.1)).max());
    let state = match (start, end) {
        (Some(a), _) if d < a => "before",
        (_, Some(b)) if d > b => "after",
        _ => "during",
    };
    let day_number = match (state, start) {
        ("during", Some(a)) => Some((d - a).num_days() + 1),
        _ => None,
    };
    TodayCalc {
        date: d,
        stop: stop.cloned(),
        state,
        day_number,
    }
}

/// The contract documents no 400 for `date` and `tz`, so an unusable value is ignored (the clock and stop zone apply).
pub fn parse_params(date: Option<&str>, tz: Option<&str>) -> (Option<NaiveDate>, Option<Tz>) {
    (
        date.and_then(parse_date),
        tz.and_then(|x| x.parse::<Tz>().ok()),
    )
}

pub fn empty_day(date: &str) -> Day {
    Day {
        date: date.into(),
        version: 1,
        ..Default::default()
    }
}

/// The lodging for the night: the latest check-in on or before the date whose check-out is not before it.
pub fn lodging_for(lodgings: &[Lodging], date: NaiveDate) -> Option<&Lodging> {
    lodgings
        .iter()
        .filter_map(|l| {
            let a = parse_date(l.check_in_date.as_deref()?)?;
            let o = l
                .check_out_date
                .as_deref()
                .and_then(parse_date)
                .unwrap_or(a);
            (a <= date && date <= o).then_some((a, l))
        })
        .max_by_key(|(a, _)| *a)
        .map(|(_, l)| l)
}

/// Legs that leave or arrive on the date (local times start with the date).
pub fn legs_on<'a>(legs: &'a [Leg], date: &str) -> Vec<&'a Leg> {
    legs.iter()
        .filter(|l| {
            l.depart_at.as_deref().is_some_and(|x| x.starts_with(date))
                || l.arrive_at.as_deref().is_some_and(|x| x.starts_with(date))
        })
        .collect()
}

impl App {
    pub fn calc_today(
        &self,
        b: &Bundle,
        date: Option<&str>,
        tz: Option<&str>,
    ) -> ApiResult<TodayCalc> {
        let (d, z) = parse_params(date, tz);
        Ok(compute_today(
            self.now(),
            d,
            z,
            &b.stops,
            b.meta.start_date.as_deref().and_then(parse_date),
            b.meta.end_date.as_deref().and_then(parse_date),
        ))
    }

    pub async fn today(
        &self,
        uid: &str,
        tid: &str,
        date: Option<&str>,
        tz: Option<&str>,
    ) -> ApiResult<TodayView> {
        self.need(tid, uid, Role::Viewer).await?;
        let b = self.load_bundle(tid).await?;
        let c = self.calc_today(&b, date, tz)?;
        let ds = c.date.format("%Y-%m-%d").to_string();
        let destination = match c.stop.as_ref().and_then(|s| s.country.clone()) {
            Some(country) => {
                let (home, cur) = self.home_of(uid).await?;
                self.destination_if_foreign(&country, home.as_deref(), cur.as_deref())
                    .await
            }
            None => None,
        };
        let mut day = b
            .days
            .iter()
            .find(|d| d.date == ds)
            .cloned()
            .unwrap_or_else(|| empty_day(&ds));
        day.stop_id = c.stop.as_ref().map(|s| s.id.clone());
        Ok(TodayView {
            state: c.state.into(),
            day_number: c.day_number,
            lodging: lodging_for(&b.lodgings, c.date).cloned(),
            legs: Some(legs_on(&b.legs, &ds).into_iter().cloned().collect()),
            stop: c.stop,
            day: Some(day),
            destination,
            date: ds,
        })
    }
}
