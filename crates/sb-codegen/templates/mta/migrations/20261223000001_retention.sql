-- Rétention des mails abandonnés et des bounces (`src/mta/retention.rs`).

-- Date de l'abandon (`failed`, `bounced`). NULL sur les lignes d'avant cette colonne : la purge prend alors
-- `next_attempt_at`, la date prévue de la dernière tentative.
ALTER TABLE mail_queue ADD COLUMN ended_at TIMESTAMPTZ;

-- Index partiel : la purge ne lit que les lignes terminales trop anciennes.
CREATE INDEX idx_mail_queue_ended
    ON mail_queue (COALESCE(ended_at, next_attempt_at))
    WHERE status IN ('failed', 'bounced');

CREATE INDEX idx_bounces_received_at ON bounces (received_at);
