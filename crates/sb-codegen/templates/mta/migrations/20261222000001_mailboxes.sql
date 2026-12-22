-- Les boîtes mail des utilisateurs (`PUT /mailboxes/{key}`). Le mot de passe est chiffré (voir `src/mailbox.rs`).
CREATE TABLE mailboxes (
    key             TEXT        PRIMARY KEY,
    email           TEXT        NOT NULL,
    name            TEXT        NOT NULL,
    host            TEXT        NOT NULL,
    port            INT         NOT NULL,
    security        TEXT        NOT NULL CHECK (security IN ('starttls', 'tls', 'none')),
    username        TEXT        NOT NULL,
    password_sealed BYTEA       NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
