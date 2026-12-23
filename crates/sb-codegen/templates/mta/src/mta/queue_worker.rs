//! Worker de la file d'attente : lit les jobs `pending` dans `mail_queue`,
//! construit le message MIME, le signe en DKIM, résout les MX et livre via SMTP.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use crate::core::config::Config;
use anyhow::{Context, Result};
use futures::stream::{FuturesUnordered, StreamExt};
use rand::RngExt;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    mail_failure::{self, Failure},
    mailbox, message,
    metrics::{self, DELIVERIES, DELIVERY_DURATION},
    mta::{dkim, dns, smtp},
    template::{EmailEvent, TemplateEngine},
};

// ─── Types de statuts (miroir de l'enum PostgreSQL `mail_status`) ─────────────

#[derive(Debug, Clone, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "mail_status", rename_all = "lowercase")]
pub enum MailStatus {
    Pending,
    Sending,
    Sent,
    Failed,
    Bounced,
}

// ─── Struct de la ligne DB ────────────────────────────────────────────────────

#[derive(Debug, sqlx::FromRow)]
struct MailJob {
    id: Uuid,
    event_type: String,
    recipient: String,
    payload: Value, // JSONB → serde_json::Value
}

// ─── État partagé du worker ───────────────────────────────────────────────────

pub struct WorkerState {
    pub db: PgPool,
    pub config: Arc<Config>,
}

// ─── Boucle principale ────────────────────────────────────────────────────────

/// Démarre la boucle infinie du worker.
///
/// Comportement :
/// - Charge jusqu'à `worker_batch_size` jobs et les traite tous en parallèle
///   (concurrence limitée par `worker_concurrency` connexions SMTP simultanées).
/// - Si le batch était plein → il reste probablement des jobs → relance immédiatement.
/// - Si le batch était vide ou partiel → dort 5s avant le prochain cycle.
pub async fn run(state: WorkerState) -> ! {
    let batch_size = state.config.worker_batch_size;
    let concurrency = state.config.worker_concurrency;
    tracing::info!(batch_size, concurrency, "Queue worker démarré");

    let state = Arc::new(state);
    let mut counted: Option<Instant> = None;

    loop {
        if counted.is_none_or(|at| at.elapsed() >= metrics::QUEUE_JOBS_EVERY) {
            if let Err(e) = metrics::refresh_queue_jobs(&state.db).await {
                tracing::warn!(error = %e, "Rafraîchissement de mta_queue_jobs échoué");
            }
            counted = Some(Instant::now());
        }
        match tick(state.clone(), batch_size, concurrency).await {
            Ok(n) if n == batch_size as usize => {
                tracing::debug!(processed = n, "Batch plein, enchaînement immédiat");
            }
            Ok(n) if n > 0 => {
                tracing::info!(processed = n, "Batch traité");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            Ok(_) => {
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            Err(e) => {
                tracing::error!(error = %e, "Erreur dans le queue worker");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

// ─── Une itération de la boucle ───────────────────────────────────────────────

async fn tick(state: Arc<WorkerState>, batch_size: u32, concurrency: usize) -> Result<usize> {
    // Templates relus à chaque cycle (une modification en base s'applique sans
    // redémarrage), avant de verrouiller : une erreur ici ne laisse aucun job en `sending`.
    let templates = Arc::new(TemplateEngine::load(&state.db).await?);

    // ── 1. Récupérer et verrouiller un batch de jobs ──────────────────────────
    let mut tx = state.db.begin().await?;

    let jobs: Vec<MailJob> = sqlx::query_as(
        r#"
        SELECT id, event_type, recipient, payload
        FROM   mail_queue
        WHERE  status = 'pending'
          AND  next_attempt_at <= NOW()
        ORDER  BY next_attempt_at
        LIMIT  $1
        FOR UPDATE SKIP LOCKED
        "#,
    )
    .bind(batch_size as i64)
    .fetch_all(&mut *tx)
    .await?;

    if jobs.is_empty() {
        tx.rollback().await?;
        return Ok(0);
    }

    let count = jobs.len();

    // Marquer tout le batch comme `sending` en une seule requête
    let ids: Vec<Uuid> = jobs.iter().map(|j| j.id).collect();
    sqlx::query(
        "UPDATE mail_queue
         SET    status = 'sending', attempts = attempts + 1
         WHERE  id = ANY($1)",
    )
    .bind(&ids)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    // ── 2. Traiter tous les jobs en parallèle, concurrence limitée ────────────
    let semaphore = Arc::new(tokio::sync::Semaphore::new(concurrency));

    let mut futures: FuturesUnordered<_> = jobs
        .into_iter()
        .map(|job| {
            let sem = semaphore.clone();
            let state = state.clone();
            let templates = templates.clone();
            tokio::spawn(async move {
                let _permit = sem.acquire_owned().await;
                let id = job.id;
                let event_type = job.event_type.clone();
                let mailbox = mailbox_key(&job).unwrap_or_default();
                let timer = DELIVERY_DURATION.start_timer();
                let outcome = process_job(&state, &templates, job).await;
                timer.observe_duration();
                (id, event_type, mailbox, outcome)
            })
        })
        .collect();

    while let Some(result) = futures.next().await {
        let (id, event_type, mailbox, outcome) = result.map_err(|e| anyhow::anyhow!("tokio join: {e}"))?;
        match outcome {
            Ok(message_id) => {
                DELIVERIES
                    .with_label_values(&[event_type.as_str(), "sent"])
                    .inc();
                match delete_sent(&state.db, id).await {
                    Ok(()) => tracing::info!(%id, %message_id, "Email livré ✓"),
                    Err(e) => tracing::error!(%id, error = %e, "Suppression BDD échouée"),
                }
            }
            Err(e) => {
                tracing::warn!(%id, error = %e, "Échec de livraison");
                // La boîte de l'utilisateur est en cause : l'application l'apprend si l'échec est définitif.
                let failure = mailbox::failure_code(&e)
                    .filter(|_| !mailbox.is_empty())
                    .map(|code| Failure {
                        mailbox: &mailbox,
                        code: code.as_str(),
                        mail_event: &event_type,
                    });
                let next = if is_permanent(&e) {
                    fail_now(&state.db, id, &format!("{e:#}"), failure).await
                } else {
                    reschedule_or_fail(&state.db, id, &format!("{e:#}"), failure).await
                };
                match next {
                    Ok(Retry::Scheduled) => {
                        DELIVERIES
                            .with_label_values(&[event_type.as_str(), "retry"])
                            .inc();
                    }
                    Ok(Retry::GaveUp) => {
                        DELIVERIES
                            .with_label_values(&[event_type.as_str(), "failed"])
                            .inc();
                    }
                    Err(e) => tracing::error!(%id, error = %e, "Replanification échouée"),
                }
            }
        }
    }

    Ok(count)
}

// ─── Traitement d'un job ──────────────────────────────────────────────────────

async fn process_job(
    state: &WorkerState,
    templates: &TemplateEngine,
    job: MailJob,
) -> Result<String> {
    // 1. récupérer le recipient
    let recipient = &job.recipient;

    // 2. Identifier l'événement NATS et vérifier qu'il est supporté
    let event = EmailEvent::from_subject(&job.event_type)
        .ok_or_else(|| anyhow::anyhow!("type d'événement inconnu : '{}'", job.event_type))?;

    // 4. Rendu des templates HTML + texte
    let vars = payload_to_map(&job.payload)?;
    let rendered = templates.render(&event, &vars)?;

    // La boîte mail de l'utilisateur, si la règle en demande une.
    let rule = event.rule();
    let mailbox = mailbox::of_event(
        &state.db,
        state.config.mailboxes.as_ref(),
        rule.mailbox_key(&vars),
        rule.mailbox_optional,
    )
    .await?;
    let tags = state.config.tags_format.headers(&rule.tags_of(&vars));

    // 5. Construire le nom d'affichage du destinataire depuis le payload
    let display_name = build_display_name(&vars);
    if let Some(mailbox) = mailbox {
        // Le serveur de la boîte signe le mail : pas de DKIM ici.
        let domain = mailbox.email.rsplit('@').next().unwrap_or_default();
        let msg = message::build(
            &mailbox.email,
            &mailbox.name,
            recipient,
            display_name.as_deref(),
            event.reply_to(&vars),
            &rendered.subject,
            &rendered.html,
            &rendered.text,
            domain,
        )
        .map_err(unbuilt)?;
        let raw = [tags.as_bytes(), &msg.raw].concat();
        mailbox.deliver(recipient, &raw).await?;
        return Ok(msg.message_id);
    }
    // L'expéditeur est fixé par la règle de l'événement (jamais par le payload) ; inconnu = échec définitif.
    let identity = state.config.identity(event.sender_id())?;
    let sender_name = event.sender_name(&vars, &identity.name);
    let reply_to = event.reply_to(&vars);

    // 6. Construire le message MIME
    let msg = message::build(
        &identity.email,
        &sender_name,
        recipient,
        display_name.as_deref(),
        reply_to,
        &rendered.subject,
        &rendered.html,
        &rendered.text,
        &identity.dkim_domain,
    )?;

    // 7. Signer avec DKIM (la clé de l'expéditeur)
    let raw = [tags.as_bytes(), &msg.raw].concat();
    let signed = dkim::sign(
        &raw,
        &identity.dkim_private_key_pem,
        &identity.dkim_domain,
        &identity.dkim_selector,
    )?;

    // 8. Déterminer la liste des hôtes SMTP cibles
    //    - Mode relay (SMTP_HOST défini) : livraison directe via le smarthost (ex: Mailpit en dev)
    //    - Mode MTA direct : lookup DNS MX puis essai dans l'ordre de priorité
    let (via, smtp_targets): (smtp::Via, Vec<(String, u16)>) = match &state.config.smtp_relay_host {
        Some(relay_host) => {
            tracing::debug!(
                relay = %relay_host,
                port = state.config.smtp_relay_port,
                "Mode relay SMTP — bypass DNS MX"
            );
            let relay = (relay_host.clone(), state.config.smtp_relay_port);
            (smtp::Via::Relay, vec![relay])
        }
        None => {
            let domain = dns::domain_of(recipient)?;
            let mx_records = dns::resolve_mx(domain).await?;
            if mx_records.is_empty() {
                anyhow::bail!("Aucun MX trouvé pour {domain}");
            }
            let targets = mx_records.into_iter().map(|mx| (mx.host, 25)).collect();
            (smtp::Via::Mx, targets)
        }
    };

    // 9. Livrer via SMTP en essayant les cibles dans l'ordre
    let mut last_err = None;
    for (host, port) in &smtp_targets {
        match smtp::deliver(
            via,
            host,
            *port,
            &state.config.smtp_from_email,
            recipient,
            &signed,
            &state.config.dkim_domain,
        )
        .await
        {
            Ok(()) => return Ok(msg.message_id),
            Err(e) => {
                tracing::warn!(%host, %port, error = %e, "Hôte SMTP suivant essayé");
                last_err = Some(e);
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("tous les hôtes SMTP ont échoué")))
}

// ─── Replanification / abandon ────────────────────────────────────────────────

/// Suite donnée à un échec de livraison.
enum Retry {
    /// Nouvelle tentative planifiée (backoff exponentiel).
    Scheduled,
    /// Abandon : `max_attempts` atteint, job passé en `failed`.
    GaveUp,
}

/// Un échec qu'une nouvelle tentative ne changera pas (expéditeur inconnu, adresse mal formée) : pas de backoff.
pub(crate) fn is_permanent(e: &anyhow::Error) -> bool {
    e.downcast_ref::<crate::core::config::UnknownSender>()
        .is_some()
        || e.downcast_ref::<message::InvalidAddress>().is_some()
        || e.downcast_ref::<mailbox::UnknownMailbox>().is_some()
        // Refus définitif du serveur de la boîte (identifiants, adresse).
        || e.downcast_ref::<mailbox::SendError>()
            .is_some_and(|e| e.permanent)
}

/// Le message d'une boîte n'a pas pu être construit : pour de bon si une adresse de l'événement est mal formée.
fn unbuilt(e: anyhow::Error) -> mailbox::SendError {
    let invalid = e.downcast_ref::<message::InvalidAddress>();
    let code = match invalid {
        Some(address) if address.role == message::RECIPIENT => mailbox::Code::DestinataireRefuse,
        _ => mailbox::Code::ErreurInterne,
    };
    mailbox::SendError::new(code, invalid.is_some(), format!("{e:#}"))
}

/// La clé de la boîte que demande la règle de l'événement.
fn mailbox_key(job: &MailJob) -> Option<String> {
    let field = EmailEvent::from_subject(&job.event_type)?.rule().mailbox_field?;
    job.payload.get(field)?.as_str().map(str::to_owned)
}

/// Passe le mail en `failed` et, s'il devait partir d'une boîte, le dit dans la même transaction.
async fn give_up(db: &PgPool, id: Uuid, reason: &str, failure: Option<Failure<'_>>) -> Result<()> {
    let mut tx = db.begin().await?;
    // `ended_at` : la date dont part la rétention (`retention.rs`).
    sqlx::query(
        "UPDATE mail_queue SET status = 'failed', error = $2, ended_at = NOW() WHERE id = $1",
    )
    .bind(id)
    .bind(reason)
    .execute(&mut *tx)
    .await?;
    if let Some(failure) = &failure {
        mail_failure::publish(&mut tx, failure).await?;
    }
    tx.commit().await?;
    if failure.is_some() {
        eda_runtime::outbox::wake();
    }
    Ok(())
}

async fn fail_now(
    db: &PgPool,
    id: Uuid,
    reason: &str,
    failure: Option<Failure<'_>>,
) -> Result<Retry> {
    give_up(db, id, reason, failure).await?;
    tracing::warn!(%id, reason, "Job marqué failed (échec définitif)");
    Ok(Retry::GaveUp)
}

/// `cause` est gardée dans `error`, que le mail soit repris ou abandonné.
async fn reschedule_or_fail(
    db: &PgPool,
    id: Uuid,
    cause: &str,
    failure: Option<Failure<'_>>,
) -> Result<Retry> {
    // Récupère le nombre de tentatives actuelles
    let row: (i32, i32) =
        sqlx::query_as("SELECT attempts, max_attempts FROM mail_queue WHERE id = $1")
            .bind(id)
            .fetch_one(db)
            .await?;
    let (attempts, max_attempts) = row;

    if attempts >= max_attempts {
        let reason = format!("abandon après {attempts} tentatives : {cause}");
        give_up(db, id, &reason, failure).await?;
        tracing::warn!(%id, reason, "Job marqué failed");
        Ok(Retry::GaveUp)
    } else {
        // Backoff exponentiel : 2^attempts * 60s + jitter(0..60s)
        let delay_secs = backoff_secs(attempts);
        sqlx::query(
            "UPDATE mail_queue
             SET status = 'pending',
                 next_attempt_at = NOW() + make_interval(secs => $2),
                 error = $3
             WHERE id = $1",
        )
        .bind(id)
        .bind(delay_secs as f64)
        .bind(cause)
        .execute(db)
        .await?;
        tracing::debug!(%id, delay_secs, "Job replanifié");
        Ok(Retry::Scheduled)
    }
}

/// Formule de backoff : `min(2^n * 60, 86400) + jitter(0..60)` secondes
fn backoff_secs(attempts: i32) -> u64 {
    let base: u64 = 2u64
        .saturating_pow(attempts as u32)
        .saturating_mul(60)
        .min(86400); // max 24h
    let jitter = rand::rng().random_range(0..60u64);
    base + jitter
}

// ─── Helpers ──────────────────────────────────────────────────────────────────

fn payload_to_map(value: &Value) -> Result<HashMap<String, Value>> {
    match value {
        Value::Object(map) => Ok(map.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
        _ => anyhow::bail!("payload JSONB n'est pas un objet"),
    }
}

/// Nom affiché du destinataire (en-tête `To`), d'après les champs de l'événement.
fn build_display_name(vars: &HashMap<String, Value>) -> Option<String> {
    let firstname = vars.get("firstname").and_then(|v| v.as_str());
    let name = vars.get("name").and_then(|v| v.as_str());
    match (firstname, name) {
        (Some(f), Some(n)) => Some(format!("{f} {n}")),
        (Some(f), None) => Some(f.to_string()),
        (None, Some(n)) => Some(n.to_string()),
        // Ni `firstname` ni `name` : `clientName`, si l'événement le porte.
        _ => vars
            .get("clientName")
            .and_then(|v| v.as_str())
            .map(str::to_string),
    }
}

// ─── Insertion dans la file ───────────────────────────────────────────────────

/// Insère un nouveau job dans `mail_queue`.
/// `recipient_enc` doit déjà être chiffré (produit par `crypto::encrypt`).
pub async fn enqueue(
    db: &PgPool,
    event_type: &str,
    recipient: &str,
    payload: &Value,
) -> Result<Uuid> {
    let id: (Uuid,) = sqlx::query_as(
        r#"
        INSERT INTO mail_queue (event_type, recipient, payload)
        VALUES ($1, $2, $3)
        RETURNING id
        "#,
    )
    .bind(event_type)
    .bind(recipient)
    .bind(payload)
    .fetch_one(db)
    .await?;

    Ok(id.0)
}

// ─── Corrélation bounce ───────────────────────────────────────────────────────

/// Met à jour le statut d'un job à `bounced` en corrélant via le `message_id`.
/// Insère également une ligne dans la table `bounces`.
pub async fn record_bounce(
    db: &PgPool,
    message_id: &str,
    bounce_type: &str,
    bounce_code: Option<i32>,
    raw_dsn: &str,
) -> Result<()> {
    // 1. Mettre à jour mail_queue
    sqlx::query("UPDATE mail_queue SET status = 'bounced', ended_at = NOW() WHERE message_id = $1")
        .bind(message_id)
        .execute(db)
        .await?;

    // 2. Insérer dans bounces
    sqlx::query(
        r#"
        INSERT INTO bounces (message_id, bounce_type, bounce_code, raw_dsn)
        VALUES ($1, $2, $3, $4)
        "#,
    )
    .bind(message_id)
    .bind(bounce_type)
    .bind(bounce_code)
    .bind(raw_dsn)
    .execute(db)
    .await?;

    Ok(())
}

// ─── Correction statut sending → pending au démarrage ─────────────────────────
// ─── Suppression BDD après envoi ─────────────────────────────────────────────

/// Supprime la ligne de `mail_queue` après livraison réussie : la BDD ne
/// conserve que les jobs en attente, en erreur ou en cours de retry.
async fn delete_sent(db: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM mail_queue WHERE id = $1")
        .bind(id)
        .execute(db)
        .await
        .context("DELETE mail_queue après envoi")?;
    Ok(())
}

// ─── Correction statut sending → pending au démarrage ─────────────────────────
/// Remet les jobs bloqués en `sending` à `pending` au redémarrage du service.
/// (Prévu pour les crashs en cours de traitement)
pub async fn reset_stale_sending(db: &PgPool) -> Result<u64> {
    let res = sqlx::query(
        "UPDATE mail_queue SET status = 'pending', next_attempt_at = NOW()
         WHERE status = 'sending'",
    )
    .execute(db)
    .await?;
    Ok(res.rows_affected())
}

#[cfg(test)]
mod extra_tests {
    use super::*;
    use crate::mta_rules::EVENT_RULES;
    use serde_json::json;

    fn vars(value: Value) -> HashMap<String, Value> {
        payload_to_map(&value).unwrap()
    }

    /// L'échec d'un mail parti d'une boîte est dit une fois, avec la clé et le code, sans adresse ni contenu.
    #[sqlx::test(migrations = "./migrations")]
    async fn a_mail_that_fails_for_good_is_told_when_the_project_names_a_topic(db: PgPool) {
        let Some(topic) = mail_failure::TOPIC else { return };
        eda_runtime::outbox::migrate(&db).await.unwrap();
        let payload = json!({ "secret": "contenu" });
        let id = enqueue(&db, "some.event", "a@b.fr", &payload).await.unwrap();
        let failure = || {
            Some(Failure {
                mailbox: "org-1",
                code: mailbox::Code::AuthRefusee.as_str(),
                mail_event: "some.event",
            })
        };
        // Une nouvelle tentative est prévue : rien à dire encore.
        sqlx::query("UPDATE mail_queue SET attempts = 1").execute(&db).await.unwrap();
        assert!(matches!(reschedule_or_fail(&db, id, "535", failure()).await, Ok(Retry::Scheduled)));
        let told = async || -> Vec<(String, Vec<u8>)> {
            sqlx::query_as("SELECT topic, payload FROM outbox").fetch_all(&db).await.unwrap()
        };
        assert!(told().await.is_empty());
        sqlx::query("UPDATE mail_queue SET attempts = max_attempts").execute(&db).await.unwrap();
        assert!(matches!(reschedule_or_fail(&db, id, "535", failure()).await, Ok(Retry::GaveUp)));
        let rows = told().await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, topic);
        let text = String::from_utf8_lossy(&rows[0].1);
        assert!(text.contains("org-1") && text.contains("AUTH_REFUSEE"), "{text}");
        assert!(!text.contains("a@b.fr") && !text.contains("contenu"), "{text}");
        // Un mail qui ne part pas d'une boîte échoue sans rien dire.
        fail_now(&db, id, "x", None).await.unwrap();
        assert_eq!(told().await.len(), 1);
    }

    /// La cause se lit dans la file, pas seulement « trop de tentatives », et la date de l'abandon avec elle.
    #[sqlx::test(migrations = "./migrations")]
    async fn a_mail_keeps_the_cause_of_its_failure_and_the_date_it_was_given_up(db: PgPool) {
        let id = enqueue(&db, "some.event", "a@b.fr", &json!({})).await.unwrap();
        let row = async || -> (String, Option<String>, bool) {
            sqlx::query_as("SELECT status::text, error, ended_at IS NOT NULL FROM mail_queue")
                .fetch_one(&db)
                .await
                .unwrap()
        };
        assert!(matches!(reschedule_or_fail(&db, id, "DNS muet", None).await, Ok(Retry::Scheduled)));
        assert_eq!(row().await, ("pending".into(), Some("DNS muet".into()), false));
        sqlx::query("UPDATE mail_queue SET attempts = max_attempts").execute(&db).await.unwrap();
        assert!(matches!(reschedule_or_fail(&db, id, "DNS muet", None).await, Ok(Retry::GaveUp)));
        let error = "abandon après 5 tentatives : DNS muet".to_string();
        assert_eq!(row().await, ("failed".into(), Some(error), true));
    }

    /// Un destinataire qui n'est pas une adresse : un seul essai, et sa cause.
    #[sqlx::test(migrations = "./migrations")]
    async fn a_malformed_recipient_is_given_up_at_the_first_attempt(db: PgPool) {
        let Some(rule) = EVENT_RULES
            .iter()
            .find(|r| r.sender_id.is_none() && (r.mailbox_field.is_none() || r.mailbox_optional))
        else {
            return;
        };
        sqlx::query("INSERT INTO mail_templates (event_type, subject, html_body, text_body) VALUES ($1, 's', 'h', 't')")
            .bind(rule.topic)
            .execute(&db)
            .await
            .unwrap();
        enqueue(&db, rule.topic, "b029f61c1bdf2460", &json!({})).await.unwrap();
        let config = Arc::new(crate::core::config::tests::config());
        let state = Arc::new(WorkerState { db: db.clone(), config });
        assert_eq!(tick(state.clone(), 10, 1).await.unwrap(), 1);
        let (status, attempts, error): (String, i32, String) =
            sqlx::query_as("SELECT status::text, attempts, error FROM mail_queue")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!((status.as_str(), attempts), ("failed", 1), "{error}");
        assert!(error.contains("adresse destinataire invalide"), "{error}");
        assert_eq!(tick(state, 10, 1).await.unwrap(), 0);
    }

    #[test]
    fn a_malformed_address_is_also_final_for_a_mail_of_a_mailbox() {
        let build = |to: &str, reply_to: Option<&str>| {
            message::build("a@b.fr", "A", to, None, reply_to, "s", "h", "t", "b.fr").err().unwrap()
        };
        let e = unbuilt(build("b029f61c1bdf2460", None));
        assert_eq!((e.code, e.permanent), (mailbox::Code::DestinataireRefuse, true), "{e}");
        let e = unbuilt(build("a@b.fr", Some("nobody")));
        assert_eq!((e.code, e.permanent), (mailbox::Code::ErreurInterne, true), "{e}");
        assert!(!unbuilt(anyhow::anyhow!("autre")).permanent);
    }

    #[test]
    fn a_failure_is_told_only_when_the_mailbox_is_the_cause() {
        let refused = mailbox::SendError::new(mailbox::Code::AuthRefusee, true, "535");
        let refused = anyhow::Error::from(refused);
        assert!(is_permanent(&refused));
        assert_eq!(mailbox::failure_code(&refused), Some(mailbox::Code::AuthRefusee));
        let unknown = anyhow::Error::from(mailbox::UnknownMailbox("org-1".into()));
        assert_eq!(mailbox::failure_code(&unknown), Some(mailbox::Code::BoiteInconnue));
        assert_eq!(mailbox::failure_code(&anyhow::anyhow!("MX")), None);
    }

    #[test]
    fn backoff_doubles_from_two_minutes_with_under_a_minute_of_jitter() {
        for (attempts, base) in [(0, 60), (1, 120), (2, 240), (3, 480), (4, 960)] {
            for _ in 0..50 {
                let delay = backoff_secs(attempts);
                assert!(
                    (base..base + 60).contains(&delay),
                    "tentative {attempts} : {delay}"
                );
            }
        }
    }

    #[test]
    fn backoff_is_capped_at_24h_and_never_overflows() {
        for attempts in [11, 20, 63, 64, 1000, i32::MAX] {
            let delay = backoff_secs(attempts);
            assert!(
                (86_400..86_460).contains(&delay),
                "tentative {attempts} : {delay}"
            );
        }
    }

    #[test]
    fn only_a_json_object_is_a_valid_payload() {
        assert!(payload_to_map(&json!({ "a": 1 })).is_ok());
        for bad in [json!([1]), json!("x"), json!(null), json!(3)] {
            assert!(payload_to_map(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn display_name_prefers_firstname_and_name_then_falls_back_to_client_name() {
        assert_eq!(
            build_display_name(&vars(json!({ "firstname": "Camille", "name": "Dupont" })))
                .as_deref(),
            Some("Camille Dupont")
        );
        assert_eq!(
            build_display_name(&vars(json!({ "firstname": "Camille" }))).as_deref(),
            Some("Camille")
        );
        assert_eq!(
            build_display_name(&vars(json!({ "name": "Dupont" }))).as_deref(),
            Some("Dupont")
        );
        assert_eq!(
            build_display_name(&vars(json!({ "clientName": "Mme Dubois" }))).as_deref(),
            Some("Mme Dubois")
        );
        assert_eq!(build_display_name(&vars(json!({ "name": 3 }))), None);
        assert_eq!(build_display_name(&vars(json!({}))), None);
    }
}
