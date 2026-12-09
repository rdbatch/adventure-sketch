//! CloudWatch Embedded Metric Format (EMF): one JSON line on stdout per event. CloudWatch Logs turns the line into
//! metrics. No API call, no PutMetricData cost; only custom-metric storage is billed (one per name + dimension set).
//!
//! Rules enforced here, so no call site can break them:
//! - Dimension names come from [`ALLOWED_DIMS`] (all low cardinality). Anything else is dropped.
//! - Dimension values are cut to 64 chars, and anything but `[A-Za-z0-9 _./:{}-]` becomes `_`. Empty becomes `none`.
//! - Non-finite metric values are dropped.
//! - Nothing is written unless `STAGE` is set (so local runs and unit tests stay quiet), except while a test
//!   capture is active.
//!
//! Namespace: `AdventureSketch/<STAGE>`.
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::sync::OnceLock;

/// Every dimension name that may be used. Never add an id, token, email or free text here.
pub const ALLOWED_DIMS: &[&str] = &[
    "Route", "Outcome", "Code", "Country", "Result", "Tool", "Job",
];

#[derive(Clone, Copy)]
pub enum Unit {
    Count,
    Milliseconds,
    Seconds,
    None,
}

impl Unit {
    fn as_str(self) -> &'static str {
        match self {
            Unit::Count => "Count",
            Unit::Milliseconds => "Milliseconds",
            Unit::Seconds => "Seconds",
            Unit::None => "None",
        }
    }
}

struct Directive {
    sets: Vec<Vec<&'static str>>,
    metrics: Vec<(&'static str, Vec<f64>, Unit)>,
}

/// Builder for one EMF line. `dim` sets values; `group` starts a directive that lists which dimension sets
/// (each a list of names previously set with `dim`) the following metrics are published under. `&[]` is the
/// aggregate with no dimension.
#[derive(Default)]
pub struct Emf {
    dims: Vec<(&'static str, String)>,
    props: Map<String, Value>,
    dirs: Vec<Directive>,
}

pub fn clean(v: &str) -> String {
    let s: String = v
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || " _./:{}-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.trim().is_empty() {
        "none".into()
    } else {
        s
    }
}

impl Emf {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn dim(mut self, name: &'static str, value: &str) -> Self {
        if ALLOWED_DIMS.contains(&name) && !self.dims.iter().any(|(n, _)| *n == name) {
            self.dims.push((name, clean(value)));
        } else {
            debug_assert!(false, "dimension {name} is not allowed");
        }
        self
    }
    /// A searchable field in the log line that is NOT a dimension (no metric cost). Never put secrets here.
    pub fn prop(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.props.insert(name.to_string(), value.into());
        self
    }
    pub fn group(mut self, sets: &[&[&'static str]]) -> Self {
        let sets = sets
            .iter()
            .filter(|s| s.iter().all(|n| self.dims.iter().any(|(d, _)| d == n)))
            .map(|s| s.to_vec())
            .collect::<Vec<_>>();
        debug_assert!(!sets.is_empty(), "group needs at least one dimension set");
        self.dirs.push(Directive {
            sets,
            metrics: Vec::new(),
        });
        self
    }
    pub fn metric(self, name: &'static str, value: f64, unit: Unit) -> Self {
        self.metrics(name, &[value], unit)
    }
    /// Several samples in one line (up to 100): CloudWatch computes percentiles over them.
    pub fn metrics(mut self, name: &'static str, values: &[f64], unit: Unit) -> Self {
        let v: Vec<f64> = values
            .iter()
            .copied()
            .filter(|x| x.is_finite())
            .take(100)
            .collect();
        if let (false, Some(d)) = (v.is_empty(), self.dirs.last_mut()) {
            d.metrics.push((name, v, unit));
        }
        self
    }

    /// The EMF document, or None when there is nothing to publish.
    pub fn to_value(&self, namespace: &str, now_ms: i64) -> Option<Value> {
        let dirs: Vec<&Directive> = self.dirs.iter().filter(|d| !d.metrics.is_empty()).collect();
        if dirs.is_empty() {
            return None;
        }
        let mut doc = self.props.clone();
        for (n, v) in &self.dims {
            doc.insert((*n).into(), Value::String(v.clone()));
        }
        let mut decl = Vec::new();
        for d in dirs {
            let mut ms = Vec::new();
            for (n, vals, unit) in &d.metrics {
                doc.insert(
                    (*n).into(),
                    if vals.len() == 1 {
                        json!(vals[0])
                    } else {
                        json!(vals)
                    },
                );
                ms.push(json!({"Name": n, "Unit": unit.as_str()}));
            }
            decl.push(json!({"Namespace": namespace, "Dimensions": d.sets, "Metrics": ms}));
        }
        doc.insert(
            "_aws".into(),
            json!({"Timestamp": now_ms, "CloudWatchMetrics": decl}),
        );
        Some(Value::Object(doc))
    }

    pub fn emit(self) {
        let capturing = CAPTURE.with(|c| c.borrow().is_some());
        let ns = match (namespace(), capturing) {
            (Some(n), _) => n,
            (None, true) => "AdventureSketch/test".to_string(),
            (None, false) => return,
        };
        let Some(v) = self.to_value(&ns, chrono::Utc::now().timestamp_millis()) else {
            return;
        };
        let line = v.to_string();
        let taken = CAPTURE.with(|c| {
            if let Some(buf) = c.borrow_mut().as_mut() {
                buf.push(v);
                true
            } else {
                false
            }
        });
        if !taken {
            println!("{line}");
        }
    }
}

fn namespace() -> Option<String> {
    static NS: OnceLock<Option<String>> = OnceLock::new();
    NS.get_or_init(|| {
        std::env::var("STAGE")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|s| format!("AdventureSketch/{}", clean(&s)))
    })
    .clone()
}

thread_local! {
    static CAPTURE: RefCell<Option<Vec<Value>>> = const { RefCell::new(None) };
}

/// Test sink: start collecting this thread's EMF lines instead of printing. Works with `#[tokio::test]`
/// (current-thread runtime). Take the lines with [`capture_take`].
pub fn capture_start() {
    CAPTURE.with(|c| *c.borrow_mut() = Some(Vec::new()));
}

pub fn capture_take() -> Vec<Value> {
    CAPTURE.with(|c| c.borrow_mut().take().unwrap_or_default())
}

/// All values of metric `name` found in captured lines, with the dimension values of its line.
pub fn find(lines: &[Value], name: &str) -> Vec<(f64, Value)> {
    lines
        .iter()
        .filter_map(|l| {
            let v = l.get(name)?;
            let x = v.as_f64().or_else(|| v.as_array()?.first()?.as_f64())?;
            Some((x, l.clone()))
        })
        .collect()
}

/// Milliseconds since `start`.
pub fn ms_since(start: std::time::Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_valid_emf() {
        let v = Emf::new()
            .dim("Route", "GET /trips/{tid}")
            .prop("requestId", "r-1")
            .group(&[&["Route"], &[]])
            .metric("Requests", 1.0, Unit::Count)
            .metrics("LatencyMs", &[3.0, 5.0], Unit::Milliseconds)
            .to_value("AdventureSketch/dev", 1700000000000)
            .unwrap();
        let d = &v["_aws"]["CloudWatchMetrics"][0];
        assert_eq!(d["Namespace"], "AdventureSketch/dev");
        assert_eq!(d["Dimensions"], json!([["Route"], []]));
        assert_eq!(d["Metrics"][0], json!({"Name":"Requests","Unit":"Count"}));
        assert_eq!(d["Metrics"][1]["Unit"], "Milliseconds");
        assert_eq!(v["_aws"]["Timestamp"], 1700000000000i64);
        assert_eq!(v["Route"], "GET /trips/{tid}");
        assert_eq!(v["Requests"], 1.0);
        assert_eq!(v["LatencyMs"], json!([3.0, 5.0]));
        assert_eq!(v["requestId"], "r-1");
    }

    #[test]
    fn every_declared_dimension_is_in_the_line_and_allowed() {
        let v = Emf::new()
            .dim("Outcome", "ok")
            .dim("Country", "AU")
            .group(&[&["Outcome"], &["Outcome", "Country"]])
            .metric("ResearchJobs", 1.0, Unit::Count)
            .to_value("AdventureSketch/dev", 1)
            .unwrap();
        for set in v["_aws"]["CloudWatchMetrics"][0]["Dimensions"]
            .as_array()
            .unwrap()
        {
            for n in set.as_array().unwrap() {
                let n = n.as_str().unwrap();
                assert!(ALLOWED_DIMS.contains(&n));
                assert!(v.get(n).is_some());
            }
        }
    }

    #[test]
    #[cfg(not(debug_assertions))]
    fn high_cardinality_dimension_is_dropped() {
        let e = Emf::new().dim("userId", "u1");
        assert!(e.dims.is_empty());
    }

    #[test]
    #[should_panic]
    #[cfg(debug_assertions)]
    fn high_cardinality_dimension_is_refused() {
        let _ = Emf::new().dim("tripId", "t1");
    }

    #[test]
    fn values_are_cleaned_and_bad_numbers_dropped() {
        assert_eq!(clean("a@b.com?x=1"), "a_b.com_x_1");
        assert_eq!(clean(""), "none");
        assert_eq!(clean(&"x".repeat(200)).len(), 64);
        let v =
            Emf::new()
                .dim("Result", "ok")
                .group(&[&["Result"]])
                .metric("A", f64::NAN, Unit::Count);
        assert!(v.to_value("n", 1).is_none());
    }

    #[test]
    fn capture_collects_lines_without_stage() {
        capture_start();
        Emf::new()
            .dim("Result", "ok")
            .group(&[&["Result"]])
            .metric("X", 2.0, Unit::Count)
            .emit();
        let lines = capture_take();
        assert_eq!(lines.len(), 1);
        assert_eq!(find(&lines, "X")[0].0, 2.0);
        assert_eq!(
            lines[0]["_aws"]["CloudWatchMetrics"][0]["Namespace"],
            "AdventureSketch/test"
        );
    }
}
