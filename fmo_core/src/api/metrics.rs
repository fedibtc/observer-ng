//! `GET /metrics` in Prometheus' text format: how many LNv2 and walletv2
//! payments of all observed federations ended, and how many hang. Totals only,
//! nothing per federation.
//!
//! The numbers are counted from the database, so they survive a restart. They
//! jump up when a federation that already has history is added, and start again
//! from zero when a module is replayed.

use std::fmt::Write;

use axum::extract::State;

use crate::api::AppState;
use crate::observer::FederationObserver;

pub(super) async fn get_metrics(State(state): State<AppState>) -> crate::error::Result<String> {
    Ok(state.observer.lightning_metrics().await? + &state.observer.onchain_metrics().await?)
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

    /// On-chain payments of walletv2. Empty if the module is not installed.
    pub async fn onchain_metrics(&self) -> anyhow::Result<String> {
        let conn = self.connection().await?;

        let installed: bool = conn
            .query_one(
                "SELECT to_regclass('fmo_walletv2.wallet_utxos') IS NOT NULL",
                &[],
            )
            .await?
            .get(0);
        if !installed {
            return Ok(String::new());
        }

        // A transaction is missing when the resolver still can't find it on the
        // block explorer 2 hours after the first guardian signed it: too few
        // guardians signed, nobody broadcast it, or the explorer doesn't answer.
        // After 7 days it no longer counts, so an old one can't hide a new one.
        let row = conn
            .query_one(
                "SELECT (SELECT count(*) FROM fmo_walletv2.receives),
                        (SELECT count(*) FROM fmo_walletv2.sends),
                        (SELECT count(*)
                         FROM (SELECT min(COALESCE(ci.synced_at, st.estimated_session_timestamp)) AS first_signed
                               FROM fmo_walletv2.wallet_utxos u
                               LEFT JOIN consensus_items ci USING (federation_id, session_index, item_index)
                               LEFT JOIN session_times st USING (federation_id, session_index)
                               WHERE utxo_value_msat IS NULL
                                 AND NOT EXISTS (SELECT 1 FROM fmo_walletv2.wallet_utxos known
                                                 WHERE known.federation_id = u.federation_id
                                                   AND known.txid = u.txid
                                                   AND known.utxo_value_msat IS NOT NULL)
                               GROUP BY federation_id, txid) unresolved
                         WHERE first_signed
                               BETWEEN (now() AT TIME ZONE 'utc') - INTERVAL '7 days'
                                   AND (now() AT TIME ZONE 'utc') - INTERVAL '2 hours')",
                &[],
            )
            .await?;
        let deposits: i64 = row.get(0);
        let withdrawals: i64 = row.get(1);
        let missing: i64 = row.get(2);

        Ok(format!(
            "# HELP observer_onchain_payments_total Walletv2 deposits that were claimed and withdrawals that were requested.\n\
             # TYPE observer_onchain_payments_total counter\n\
             observer_onchain_payments_total{{direction=\"deposit\"}} {deposits}\n\
             observer_onchain_payments_total{{direction=\"withdrawal\"}} {withdrawals}\n\
             # HELP observer_onchain_transactions_missing Walletv2 transactions that guardians began to sign 2 hours to 7 days ago and that the observer can't find on the block explorer.\n\
             # TYPE observer_onchain_transactions_missing gauge\n\
             observer_onchain_transactions_missing {missing}\n"
        ))
    }
}
