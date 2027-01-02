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

        // The list makes every series exist from the start, at 0. Otherwise the
        // first failure would create its series, and Prometheus' increase()
        // would miss it.
        //
        // A receive ends with one and the same kind of input, whether the
        // receiver claims it or the gateway takes it back because the invoice
        // was made wrong. Hence "ended" and not "success".
        let rows = conn
            .query(
                "SELECT s.direction, s.outcome, count(c.contract_id)
                 FROM (VALUES
                     (1, 'send', 'success', 'outgoing', 'succeeded'),
                     (2, 'send', 'failure', 'outgoing', 'refunded'),
                     (3, 'receive', 'ended', 'incoming', 'succeeded'),
                     (4, 'send', 'open', 'outgoing', 'pending'),
                     (5, 'receive', 'open', 'incoming', 'pending')
                 ) s (position, direction, outcome, type, status)
                 LEFT JOIN fmo_lnv2.contracts c ON c.type = s.type AND c.status = s.status
                 GROUP BY s.position, s.direction, s.outcome
                 ORDER BY s.position",
                &[],
            )
            .await?;

        let mut totals = String::new();
        let mut open = String::new();
        for row in rows {
            let direction: &str = row.get(0);
            let outcome: &str = row.get(1);
            let count: i64 = row.get(2);
            if outcome == "open" {
                writeln!(
                    open,
                    "observer_lightning_payments_open{{direction=\"{direction}\"}} {count}"
                )?;
            } else {
                writeln!(
                    totals,
                    "observer_lightning_payments_total{{direction=\"{direction}\",outcome=\"{outcome}\"}} {count}"
                )?;
            }
        }

        Ok(format!(
            "# HELP observer_lightning_payments_total LNv2 payments that ended. Sends: paid (success) or refunded (failure).\n\
             # TYPE observer_lightning_payments_total counter\n\
             {totals}\
             # HELP observer_lightning_payments_open LNv2 payments that were funded and have not ended.\n\
             # TYPE observer_lightning_payments_open gauge\n\
             {open}"
        ))
    }
}
