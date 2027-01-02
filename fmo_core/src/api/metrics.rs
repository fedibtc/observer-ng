//! `GET /metrics` in Prometheus' text format: how many LNv2 payments of all
//! observed federations worked, failed or are still open. Totals only, nothing
//! per federation.
//!
//! The numbers are counted from the database, so they survive a restart. They
//! jump up when a federation that already has history is added, and start again
//! from zero when the lnv2 module is replayed.

use std::fmt::Write;

use axum::extract::State;

use crate::api::AppState;
use crate::observer::FederationObserver;

pub(super) async fn get_metrics(State(state): State<AppState>) -> crate::error::Result<String> {
    Ok(state.observer.lightning_metrics().await?)
}

impl FederationObserver {
    /// Empty if the lnv2 module is not installed, so that "no data" can't be
    /// mistaken for "no failures".
    pub async fn lightning_metrics(&self) -> anyhow::Result<String> {
        let conn = self.connection().await?;

        let installed: bool = conn
            .query_one("SELECT to_regclass('fmo_lnv2.contracts') IS NOT NULL", &[])
            .await?
            .get(0);
        if !installed {
            return Ok(String::new());
        }

        // The cross join makes every series exist from the start, at 0.
        // Otherwise the first failure would create its series, and
        // Prometheus' increase() would miss it.
        let rows = conn
            .query(
                "SELECT d.direction, s.status, count(c.contract_id)
                 FROM (VALUES ('send', 'outgoing'), ('receive', 'incoming')) d (direction, type)
                 CROSS JOIN (VALUES ('succeeded'), ('refunded'), ('pending')) s (status)
                 LEFT JOIN fmo_lnv2.contracts c ON c.type = d.type AND c.status = s.status
                 GROUP BY d.direction, s.status
                 ORDER BY d.direction, s.status",
                &[],
            )
            .await?;

        let mut totals = String::new();
        let mut open = String::new();
        for row in rows {
            let direction: &str = row.get(0);
            let status: &str = row.get(1);
            let count: i64 = row.get(2);
            let outcome = match status {
                "succeeded" => "success",
                "refunded" => "failure",
                _ => {
                    writeln!(
                        open,
                        "observer_lightning_payments_open{{direction=\"{direction}\"}} {count}"
                    )?;
                    continue;
                }
            };
            writeln!(
                totals,
                "observer_lightning_payments_total{{direction=\"{direction}\",outcome=\"{outcome}\"}} {count}"
            )?;
        }

        Ok(format!(
            "# HELP observer_lightning_payments_total LNv2 payments that ended: claimed (success) or refunded (failure).\n\
             # TYPE observer_lightning_payments_total counter\n\
             {totals}\
             # HELP observer_lightning_payments_open LNv2 payments that were funded and not yet claimed or refunded.\n\
             # TYPE observer_lightning_payments_open gauge\n\
             {open}"
        ))
    }
}
