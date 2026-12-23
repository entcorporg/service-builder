//! Supprime les mails abandonnés (`failed`, `bounced`) et les bounces au-delà de `MAIL_RETENTION_DAYS` jours.
//!
//! Un mail livré est déjà supprimé par le worker. Une ligne abandonnée porte la clé de déduplication de son événement :
//! la supprimer pendant que Kafka peut encore redélivrer cet événement le ferait partir une seconde fois, d'où
//! `MIN_DAYS`.

use std::time::Duration;

use anyhow::{Context, Result, ensure};
use sqlx::PgPool;

const DEFAULT_DAYS: i32 = 30;
/// Au-dessus de la rétention par défaut des topics de Kafka (7 jours).
const MIN_DAYS: i32 = 8;
const MAX_DAYS: i32 = 3650;

/// Lignes supprimées par transaction : des verrous courts, même au premier passage sur une grosse table.
const BATCH: i64 = 1000;
const EVERY: Duration = Duration::from_secs(3600);

const PURGE_MAILS: &str = "DELETE FROM mail_queue WHERE id = ANY(ARRAY(
        SELECT id FROM mail_queue
        WHERE  status IN ('failed', 'bounced')
          AND  COALESCE(ended_at, next_attempt_at) < NOW() - make_interval(days => $1)
        LIMIT  $2
        FOR UPDATE SKIP LOCKED))";

const PURGE_BOUNCES: &str = "DELETE FROM bounces WHERE id = ANY(ARRAY(
        SELECT id FROM bounces
        WHERE  received_at < NOW() - make_interval(days => $1)
        LIMIT  $2
        FOR UPDATE SKIP LOCKED))";

/// Lit `MAIL_RETENTION_DAYS` (vide : 30).
pub fn days(value: &str) -> Result<i32> {
    if value.trim().is_empty() {
        return Ok(DEFAULT_DAYS);
    }
    let days = value.trim().parse().context("MAIL_RETENTION_DAYS invalide")?;
    ensure!(
        (MIN_DAYS..=MAX_DAYS).contains(&days),
        "MAIL_RETENTION_DAYS : de {MIN_DAYS} à {MAX_DAYS} jours (plus que la rétention des topics, sinon un événement \
         redélivré par Kafka renverrait son mail)"
    );
    Ok(days)
}

/// Purge au démarrage, puis toutes les heures. Un échec est journalisé et la boucle continue.
pub async fn run(db: PgPool, days: i32) {
    let mut ticker = tokio::time::interval(EVERY);
    loop {
        ticker.tick().await;
        match purge(&db, days, BATCH).await {
            Ok((0, 0)) => {}
            Ok((mails, bounces)) => tracing::info!(mails, bounces, days, "Rétention : lignes supprimées"),
            Err(e) => tracing::warn!(error = %e, "Rétention : purge échouée"),
        }
    }
}

/// Supprime ce qui a plus de `days` jours, par lots. Plusieurs réplicas peuvent purger ensemble : `SKIP LOCKED` laisse
/// à chacun les lignes qu'il a prises.
async fn purge(db: &PgPool, days: i32, batch: i64) -> Result<(u64, u64)> {
    Ok((
        drain(db, PURGE_MAILS, days, batch).await?,
        drain(db, PURGE_BOUNCES, days, batch).await?,
    ))
}

async fn drain(db: &PgPool, sql: &'static str, days: i32, batch: i64) -> Result<u64> {
    let mut total = 0;
    loop {
        let deleted = sqlx::query(sql)
            .bind(days)
            .bind(batch)
            .execute(db)
            .await?
            .rows_affected();
        total += deleted;
        if deleted < batch as u64 {
            return Ok(total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_retention_outlives_the_topics() {
        assert_eq!(days("").unwrap(), 30);
        assert_eq!(days(" 90 ").unwrap(), 90);
        assert_eq!(days("8").unwrap(), 8);
        for bad in ["7", "0", "-1", "3651", "un mois"] {
            let e = days(bad).unwrap_err().to_string();
            assert!(e.contains("MAIL_RETENTION_DAYS"), "{bad}: {e}");
        }
    }

    /// `n` mails de ce statut, abandonnés il y a `ended` jours (`None` : ligne d'avant la colonne), dont la dernière
    /// tentative était prévue il y a `attempt` jours.
    async fn mails(db: &PgPool, n: i32, status: &str, ended: Option<i32>, attempt: i32) {
        sqlx::query(
            "INSERT INTO mail_queue (event_type, recipient, payload, status, created_at, ended_at, next_attempt_at)
             SELECT $2, 'a@b.fr', '{}', $2::mail_status, NOW() - INTERVAL '1 year',
                    NOW() - make_interval(days => $3), NOW() - make_interval(days => $4)
             FROM generate_series(1, $1)",
        )
        .bind(n)
        .bind(status)
        .bind(ended)
        .bind(attempt)
        .execute(db)
        .await
        .unwrap();
    }

    async fn left(db: &PgPool) -> Vec<(String, i64)> {
        sqlx::query_as("SELECT status::text, count(*) FROM mail_queue GROUP BY 1 ORDER BY 1")
            .fetch_all(db)
            .await
            .unwrap()
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn only_what_was_given_up_long_ago_is_deleted(db: PgPool) {
        mails(&db, 7, "failed", Some(31), 40).await;
        mails(&db, 2, "bounced", Some(31), 40).await;
        mails(&db, 3, "failed", None, 31).await;
        // Gardés : abandon récent (même d'un mail ancien), et tout ce qui n'est pas terminé.
        mails(&db, 1, "failed", Some(29), 40).await;
        mails(&db, 1, "failed", None, 29).await;
        mails(&db, 1, "pending", None, 40).await;
        mails(&db, 1, "sending", None, 40).await;
        sqlx::query(
            "INSERT INTO bounces (message_id, bounce_type, received_at)
             SELECT 'm', 'permanent', NOW() - make_interval(days => d) FROM unnest(ARRAY[29, 31, 60]) d",
        )
        .execute(&db)
        .await
        .unwrap();
        // Des lots plus petits que ce qu'il y a à supprimer.
        assert_eq!(purge(&db, 30, 5).await.unwrap(), (12, 2));
        let kept = [("failed", 2), ("pending", 1), ("sending", 1)];
        let mut kept: Vec<_> = kept.map(|(s, n)| (s.to_string(), n)).into();
        kept.sort();
        assert_eq!(left(&db).await, kept);
        assert_eq!(purge(&db, 30, 5).await.unwrap(), (0, 0));
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn two_replicas_purge_together(db: PgPool) {
        mails(&db, 500, "failed", Some(31), 31).await;
        // Une ligne tenue par un autre n'arrête personne : elle partira au passage suivant.
        let mut held = db.begin().await.unwrap();
        sqlx::query("SELECT id FROM mail_queue LIMIT 1 FOR UPDATE").execute(&mut *held).await.unwrap();
        let (a, b) = tokio::join!(purge(&db, 30, 20), purge(&db, 30, 20));
        assert_eq!(a.unwrap().0 + b.unwrap().0, 499);
        held.rollback().await.unwrap();
        assert_eq!(purge(&db, 30, 20).await.unwrap().0, 1);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn the_purge_reads_its_index(db: PgPool) {
        mails(&db, 5000, "failed", Some(1), 1).await;
        sqlx::query("ANALYZE mail_queue").execute(&db).await.unwrap();
        let plan: Vec<String> = sqlx::query_scalar(
            "EXPLAIN SELECT id FROM mail_queue WHERE status IN ('failed', 'bounced')
             AND COALESCE(ended_at, next_attempt_at) < NOW() - make_interval(days => 30) LIMIT 1000",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        assert!(plan.join("\n").contains("idx_mail_queue_ended"), "{plan:?}");
    }
}
