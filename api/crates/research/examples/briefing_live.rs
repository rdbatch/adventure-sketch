//! Live briefing jobs against real Bedrock + the real AgentCore gateway + Nager.Date. No store.
//!
//! ```text
//! AWS_PROFILE=<dev profile> AWS_REGION=us-east-2 BEDROCK_MODEL_ID=us.amazon.ergo-1.0 \
//! AGENTCORE_GATEWAY_URL=<gateway url> \
//!   cargo run -p adventure-sketch-research --example briefing_live -- "JP-1850147|Tokyo, Japan" "JP|Japan (JP)"
//! ```
//! Each argument is `<scope>|<subject>`: a city id runs the city jobs, an ISO2 code the country jobs
//! (and holidays for `YEAR`, default 2027). `JOBS=weather,dish` limits the jobs. `HOME_ISO=US HOME_NAME="the
//! United States"` runs the origin-dependent jobs (money, customs, laws) for a viewer from that country; unset
//! runs the neutral variant. Prints each result as
//! JSON plus searches, fetches and tokens per job.
use adventure_sketch_research::briefing::{HolidayApi, JobKey};
use adventure_sketch_research::sections::{self, Job};
use adventure_sketch_research::wiring::{briefing_agent_config, build_agent};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::WARN)
        .init();
    let conf = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let (agent, model) = build_agent(&conf, briefing_agent_config()).expect("agent");
    let only: Option<Vec<String>> = std::env::var("JOBS")
        .ok()
        .map(|j| j.split(',').map(String::from).collect());
    let year: i32 = std::env::var("YEAR")
        .ok()
        .and_then(|y| y.parse().ok())
        .unwrap_or(2027);
    let home_iso = std::env::var("HOME_ISO").ok();
    let home_name = std::env::var("HOME_NAME").ok();
    let home = home_iso.as_deref().zip(home_name.as_deref());
    let mut failed = 0;
    for arg in std::env::args().skip(1) {
        let (scope, subject) = arg.split_once('|').expect("<scope>|<subject>");
        let city = scope.contains('-');
        for job in Job::ALL.into_iter().filter(|j| j.is_city() == city) {
            if only
                .as_ref()
                .is_some_and(|o| !o.iter().any(|x| x == job.name()))
            {
                continue;
            }
            let t = std::time::Instant::now();
            let (r, u) = if job == Job::Holidays {
                (
                    HolidayApi::new().year(scope, year).await,
                    Default::default(),
                )
            } else {
                sections::run(&agent, job, subject, home, scope).await
            };
            let key = JobKey::new(job, scope, Some(year)).with_home(home_iso.as_deref());
            match r {
                Ok(r) => {
                    println!("== {subject} {} OK ({:.0}s, searches={} fetches={} in={} out={}, model={model})", job.name(), t.elapsed().as_secs_f64(), u.searches, u.fetches, u.input_tokens, u.output_tokens);
                    for (s, d) in &r.sections {
                        println!(
                            "-- {} {}\n{}",
                            s,
                            key.object_key(s),
                            serde_json::to_string_pretty(d).unwrap()
                        );
                    }
                    println!(
                        "-- sources: {:?}",
                        r.sources.iter().map(|s| s.url.as_str()).collect::<Vec<_>>()
                    );
                }
                Err(e) => {
                    failed += 1;
                    println!(
                        "== {subject} {} FAILED ({}): {e} (searches={} in={} out={})",
                        job.name(),
                        sections::failure_code(&e),
                        u.searches,
                        u.input_tokens,
                        u.output_tokens
                    );
                }
            }
        }
    }
    if failed > 0 {
        std::process::exit(1);
    }
}
