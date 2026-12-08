//! Destination info: currency, FX, payment research status and advisory link, per foreign country.
//! Still used by `/shared/{token}/destinations` and the today view; the member endpoints were replaced by the briefing.
use super::app::*;
use crate::countries;
use crate::models::*;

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
}
