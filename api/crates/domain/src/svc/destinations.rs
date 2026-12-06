//! Destination info: currency, FX, payment research status and advisory link, per foreign country.
use super::app::*;
use crate::countries;
use crate::error::{ApiError, ApiResult};
use crate::models::*;
use crate::ports::EnqueueOutcome;

impl App {
    pub async fn destination_info(
        &self,
        country: &str,
        home_country: Option<&str>,
        home_currency: Option<&str>,
    ) -> DestinationInfo {
        let meta = countries::get(country);
        let currency = meta
            .as_ref()
            .and_then(|m| m.currencies.first().cloned())
            .unwrap_or_else(|| "USD".into());
        let fx = match home_currency {
            Some(h) if h != currency => self.fx.rate(&currency, h).await,
            _ => None,
        };
        let mut payments = self.payments.get(country, self.now()).await;
        if payments.is_none() {
            let _ = self.research.enqueue(country, false).await;
            payments = self.payments.get(country, self.now()).await.or_else(|| {
                Some(PaymentInfo {
                    status: "pending".into(),
                    ..Default::default()
                })
            });
        }
        DestinationInfo {
            country: country.into(),
            country_name: meta.map(|m| m.name),
            currency,
            fx,
            payments,
            advisory_url: home_country.and_then(|h| countries::advisory_url(h, country)),
        }
    }

    /// `None` when the country is the home country, unknown, or the viewer has no home country.
    pub async fn destination_if_foreign(
        &self,
        country: &str,
        home_country: Option<&str>,
        home_currency: Option<&str>,
    ) -> Option<DestinationInfo> {
        let home = home_country?;
        if home == country || !countries::is_valid(country) {
            return None;
        }
        Some(
            self.destination_info(country, Some(home), home_currency)
                .await,
        )
    }

    pub async fn destinations_for(
        &self,
        stops: &[Stop],
        home_country: Option<&str>,
        home_currency: Option<&str>,
    ) -> DestinationList {
        if home_country.is_none() {
            return DestinationList {
                needs_home_country: true,
                home_currency: None,
                items: vec![],
            };
        }
        let mut seen: Vec<&str> = vec![];
        for c in stops.iter().filter_map(|s| s.country.as_deref()) {
            if !seen.contains(&c) {
                seen.push(c);
            }
        }
        let mut items = vec![];
        for c in seen {
            if let Some(d) = self
                .destination_if_foreign(c, home_country, home_currency)
                .await
            {
                items.push(d);
            }
        }
        DestinationList {
            needs_home_country: false,
            home_currency: home_currency.map(String::from),
            items,
        }
    }

    pub async fn list_destinations(&self, uid: &str, tid: &str) -> ApiResult<DestinationList> {
        self.need(tid, uid, Role::Viewer).await?;
        let stops = self.load_stops(tid).await?;
        let (home, cur) = self.home_of(uid).await?;
        Ok(self
            .destinations_for(&stops, home.as_deref(), cur.as_deref())
            .await)
    }

    /// Editor+. The country must be a stop country of the trip. 1 per 24h per country is enforced by the queue.
    pub async fn refresh_research(
        &self,
        uid: &str,
        tid: &str,
        country: &str,
    ) -> ApiResult<PaymentInfo> {
        self.need(tid, uid, Role::Editor).await?;
        if !countries::is_valid(country) {
            return Err(ApiError::bad("unknown country"));
        }
        let stops = self.load_stops(tid).await?;
        if !stops.iter().any(|s| s.country.as_deref() == Some(country)) {
            return Err(ApiError::bad("the trip has no stop in that country"));
        }
        match self.research.enqueue(country, true).await {
            Ok(EnqueueOutcome::RateLimited) => Err(ApiError::RateLimited),
            Ok(_) => Ok(PaymentInfo {
                status: "pending".into(),
                ..Default::default()
            }),
            Err(_) => Err(ApiError::Internal("research queue".into())),
        }
    }
}
