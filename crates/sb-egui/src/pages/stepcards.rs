//! The steps of a flow as cards: a tinted icon, the name of the step and what it does, and a body that opens in place
//! with the fields of the step. A condition holds two more lists of cards, `alors` and `sinon`.

use eframe::egui::{
    self, Color32, CornerRadius, Frame, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui,
    UiBuilder, Vec2,
};
use sb_app::scope::Var;
use sb_app::stepform::{self, Kind};
use sb_model::{Assignment, Condition, Expr, Field, FieldType, Project, Step};

use super::assignments::{assignments, expr_editor};
use super::common::{commit_entry, icon_btn};
use super::steps::{Flow, Loc, list_mut, new_id, step_move, vars_at};
use crate::app::App;
use crate::fonts::Weight;
use crate::icons;
use crate::theme::*;
use crate::widgets;

/// The name of a kind of step, as the web version writes it.
pub fn title(kind: &str) -> &'static str {
    match kind {
        "log" => "Journal",
        "let" => "Variable",
        "assign" => "Réassigner",
        "publish" => "Publier un événement",
        "publishLive" => "Pousser vers les navigateurs",
        "liveGrants" => "Droits modifiés (temps réel)",
        "sessionTrace" => "Trace de session (temps réel)",
        "sessionRevoke" => "Révoquer la trace de session",
        "callRpc" => "Appeler un RPC",
        "branch" => "Condition",
        "forEach" => "Pour chaque",
        "include" => "Fragment",
        "respond" => "Répondre",
        "signJwt" => "Signer un jeton",
        "verifyJwt" => "Vérifier un jeton",
        "jwks" => "Publier les clés",
        "totpGenerate" => "Activer le 2FA",
        "totpVerify" => "Vérifier un code 2FA",
        "recoveryCodes" => "Codes de récupération",
        "recoveryCodeUse" => "Utiliser un code de récupération",
        "passkeyRegisterStart" => "Passkey : début d’enregistrement",
        "passkeyRegisterFinish" => "Passkey : fin d’enregistrement",
        "passkeyLoginStart" => "Passkey : début de connexion",
        "passkeyLoginFinish" => "Passkey : fin de connexion",
        "imageSniff" => "Reconnaître une image",
        "xlsxRead" => "Lire un classeur Excel",
        "objectPut" => "Stocker un objet",
        "objectGet" => "Lire un objet",
        "objectPresignGet" => "URL de lecture signée",
        "objectPresignPut" => "URL d’envoi signée",
        "objectDelete" => "Supprimer un objet",
        "encrypt" => "Chiffrer",
        "decrypt" => "Déchiffrer",
        "verifyHmac" => "Vérifier une signature",
        "rateLimit" => "Limiter le débit",
        "meter" => "Compter une consommation",
        "nextNumber" => "Numéro suivant (sans trou)",
        "audit" => "Journaliser (audit)",
        "flag" => "Drapeau de fonctionnalité",
        "auditRead" => "Lire le journal d’audit",
        "checkQuota" => "Vérifier un quota",
        "verifyChallenge" => "Vérifier un défi anti-robots",
        "passwordStrength" => "Juger un mot de passe",
        "apiKeyCreate" => "Émettre une clé d’API",
        "apiKeyVerify" => "Vérifier une clé d’API",
        "apiKeyRevoke" => "Révoquer une clé d’API",
        "refreshRotate" => "Jeton de rafraîchissement (rotation)",
        "refreshRevoke" => "Déconnexion (révoquer la famille d’un jeton)",
        "cacheGet" => "Lire le cache",
        "cacheSet" => "Écrire en cache",
        "cacheUpdate" => "Modifier un objet en cache",
        "cacheDelete" => "Purger du cache",
        "searchPut" => "Indexer un document (recherche)",
        "searchDelete" => "Retirer un document de la recherche",
        "searchQuery" => "Rechercher (plein texte)",
        "hashPassword" => "Hacher un mot de passe",
        "verifyPassword" => "Vérifier un mot de passe",
        "randomToken" => "Jeton aléatoire",
        "sha256" => "Empreinte SHA-256",
        "pdfDocument" => "PDF : nouveau document",
        "pdfText" => "PDF : texte",
        "pdfColumns" => "PDF : deux colonnes",
        "pdfTable" => "PDF : tableau",
        "pdfFields" => "PDF : libellés et valeurs",
        "pdfImage" => "PDF : image",
        "pdfSeparator" => "PDF : espace, trait ou saut de page",
        "pdfRender" => "PDF : produire le fichier",
        "fail" => "Refuser",
        "requirePermission" => "Exiger une permission",
        "httpCall" => "Appeler une API HTTP",
        "sql" => "SQL",
        "code" => "Code Rust",
        _ => "Étape",
    }
}

/// The tint of the icon of a kind of step: (background, alpha, colour of the icon).
fn tone(kind: &str) -> (Color32, u8, Color32) {
    let (bg, a, fg) = match kind {
        "log" => (0x8f97bd, 46, 0xb6bdea),
        "let" | "assign" => (0xb482ff, 46, 0xc7a0ff),
        "publish" | "publishLive" | "liveGrants" | "sessionTrace" | "sessionRevoke" => {
            (0xffb04a, 46, 0xffb04a)
        }
        "callRpc" | "sql" | "httpCall" => (0x7886ff, 51, 0x7886ff),
        "branch" => (0xff66a0, 43, 0xff8fb8),
        "forEach" => (0xa78bfa, 43, 0xbfa8ff),
        "include" => (0x8f97bd, 46, 0xb6bdea),
        "respond" => (0x3ecf8e, 43, 0x3ecf8e),
        "fail" | "requirePermission" => (0xff6678, 38, 0xff6678),
        "rateLimit" | "meter" | "checkQuota" | "verifyChallenge" => (0xff8c5a, 41, 0xff9c6e),
        "nextNumber" | "audit" | "auditRead" | "flag" => (0x3ecf8e, 43, 0x3ecf8e),
        "cacheGet" | "cacheSet" | "cacheUpdate" | "cacheDelete" => (0x56b6ff, 41, 0x7cc8ff),
        "searchPut" | "searchDelete" | "searchQuery" => (0xff5caa, 41, 0xff7fbd),
        "code" => (0x78dcff, 38, 0x7fdcff),
        "imageSniff" | "xlsxRead" | "objectPut" | "objectGet" | "objectDelete"
        | "objectPresignGet" | "objectPresignPut" => (0x4ecdc4, 38, 0x4ecdc4),
        k if k.starts_with("pdf") => (0xff7a59, 41, 0xff9478),
        _ => (0xffc44d, 38, 0xffc44d),
    };
    (hex(bg), a, hex(fg))
}

/// One line that says what a step does, in words.
/// The summary of a step, as the head of its card shows it.
pub fn summary_of(step: &Step, kind: &str) -> String {
    summary(step, kind)
}

/// The form of a step, as its card shows it.
pub fn form_of(app: &mut App, ui: &mut Ui, step: &Step, loc: &Loc, index: usize) {
    form(app, ui, step, loc, index);
}

fn summary(step: &Step, kind: &str) -> String {
    let texts = stepform::to_texts(step);
    let get = |k: &str| {
        texts
            .iter()
            .find(|(s, _)| s.key == k)
            .map(|(_, t)| t.clone())
            .unwrap_or_default()
    };
    match kind {
        "verifyChallenge" => "résolu par le navigateur, accepté une fois".into(),
        "apiKeyCreate" => format!("pour {}, dans {}", get("owner"), get("bind")),
        "apiKeyVerify" => format!(
            "propriétaire dans {}{}",
            get("bind"),
            if get("scope").is_empty() {
                String::new()
            } else {
                format!(", portée {}", get("scope"))
            }
        ),
        "apiKeyRevoke" => get("keyId"),
        "refreshRevoke" => get("token"),
        "cacheGet" => format!(
            "{} dans {}, trouvé dans {}",
            get("key"),
            get("bind"),
            get("foundBind")
        ),
        "cacheSet" => format!(
            "{} sous {}, {}",
            get("value"),
            get("key"),
            ttl_words(&get("ttlMs"))
        ),
        "cacheUpdate" => {
            let names: Vec<String> = get("fields")
                .lines()
                .filter_map(|l| l.split('=').next())
                .map(|f| f.trim().to_string())
                .filter(|f| !f.is_empty())
                .collect();
            format!("{} de {}", names.join(", "), get("key"))
        }
        "cacheDelete" => get("key"),
        "searchPut" => format!("{} dans {}", get("value"), get("index")),
        "searchDelete" => format!("{} de {}", get("document"), get("index")),
        "searchQuery" => format!(
            "{} dans {}, vers {}",
            get("query"),
            get("index"),
            get("bind")
        ),
        "xlsxRead" => format!(
            "{} : {}, vers {}",
            get("input"),
            if get("layout") == "crosstab" {
                "un élément par case"
            } else {
                "un élément par ligne"
            },
            get("bind")
        ),
        "refreshRotate" => {
            if get("token").is_empty() {
                format!(
                    "nouvelle famille pour {}, dans {}",
                    get("subject"),
                    get("bind")
                )
            } else {
                format!("tourne {}, dans {}", get("token"), get("bind"))
            }
        }
        "passwordStrength" => format!(
            "score ≥ {}{}",
            get("minScore"),
            if get("refuseBreached") == "true" {
                ", hors fuites connues"
            } else {
                ""
            }
        ),
        "meter" => format!("{} × {}", get("amount"), get("key")),
        "nextNumber" => format!("{} dans {}", get("sequence"), get("bind")),
        "audit" => format!("{} sur {}", get("action"), get("targetType")),
        "flag" => format!(
            "{} pour {}, dans {}",
            get("key"),
            get("subject"),
            get("bind")
        ),
        "auditRead" => format!("de {}, {} par page", get("tenant"), get("limit")),
        "checkQuota" => format!("{} : {} par {}", get("key"), get("limit"), get("period")),
        "rateLimit" => format!(
            "{} par {} s{}",
            get("max"),
            get("windowSecs"),
            if get("shared") == "true" {
                ", partagé entre les instances"
            } else {
                ""
            }
        ),
        "branch" => {
            let c = get("condition");
            let c = c
                .replace("<=", "≤")
                .replace(">=", "≥")
                .replace("!=", "≠")
                .replace("==", "=");
            format!("si {c}")
        }
        "forEach" => format!("{} dans {}", get("item"), get("list")),
        "requirePermission" => format!("{} → {}", get("permission"), get("status")),
        "fail" => format!("{} {}", get("status"), get("message"))
            .trim()
            .to_string(),
        "httpCall" => format!(
            "{} {}{}",
            get("method").to_uppercase(),
            get("baseUrlEnv"),
            get("path")
        ),
        "let" => format!("{} : {}", get("name"), get("valueType")),
        "pdfDocument" => format!(
            "{}, {}{}",
            get("bind"),
            get("format").to_uppercase(),
            if get("landscape") == "true" {
                " paysage"
            } else {
                ""
            }
        ),
        "pdfText" => format!("{} · {} pt", get("text"), get("size")),
        "pdfColumns" => format!("{} | {}", get("left"), get("right")),
        "pdfTable" => {
            let titles: Vec<String> = match step {
                Step::PdfTable { columns, .. } => {
                    columns.iter().map(|c| c.header.clone()).collect()
                }
                _ => vec![],
            };
            format!(
                "{} par {} : {}",
                get("item"),
                get("rows"),
                titles.join(", ")
            )
        }
        "pdfFields" => {
            let labels: Vec<String> = get("lines")
                .lines()
                .filter_map(|l| l.split('=').next())
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            labels.join(", ")
        }
        "pdfImage" => format!("{} · {} mm", get("image"), get("widthMm")),
        "pdfSeparator" => match get("kind").as_str() {
            "line" => format!("trait · {} mm", get("heightMm")),
            "pageBreak" => "saut de page".into(),
            _ => format!("espace · {} mm", get("heightMm")),
        },
        "pdfRender" => format!("{} dans {}", get("doc"), get("bind")),
        "assign" => get("name"),
        "log" => get("message"),
        "include" => get("fragment"),
        _ => {
            let full = stepform::summary(step);
            full.split_once("  ")
                .map_or(String::new(), |(_, d)| d.to_string())
        }
    }
}

/// The name of a field of a PDF step: their words (`bind`, `rows`, `size`) do not mean what they mean elsewhere.
fn pdf_field_name(kind: &str, key: &str) -> Option<&'static str> {
    if !kind.starts_with("pdf") {
        return None;
    }
    Some(match (kind, key) {
        ("pdfDocument", "bind") => "Nom du document (ex. doc)",
        ("pdfRender", "bind") => "Fichier (base64) dans",
        (_, "doc") => "Document",
        (_, "format") => "Format des pages",
        (_, "landscape") => "Paysage",
        (_, "marginMm") => "Marges (mm)",
        (_, "title") => "Titre du fichier (vu dans le lecteur PDF)",
        (_, "footer") => "Pied de chaque page (mentions légales)",
        (_, "pageNumbers") => "Numéroter les pages (1 / 3)",
        (_, "text") => "Texte",
        (_, "size") => "Taille du texte (points)",
        (_, "bold") => "Gras",
        (_, "italic") => "Italique",
        ("pdfFields", "align") => "Côté du bloc",
        (_, "align") => "Alignement",
        (_, "color") => "Couleur (#rrggbb, vide : noir)",
        (_, "left") => "Texte de gauche",
        (_, "right") => "Texte de droite",
        (_, "rightAlign") => "Alignement du texte de droite",
        (_, "rows") => "Lignes du tableau (une liste)",
        (_, "item") => "Nom d’une ligne (ex. ligne)",
        (_, "columns") => "Colonnes",
        (_, "lines") => "Lignes (libellé = valeur)",
        (_, "widthMm") => "Largeur (mm)",
        (_, "boldLast") => "Dernière ligne en gras sous un trait (net à payer)",
        (_, "image") => "Image (PNG ou JPEG, en base64)",
        (_, "kind") => "Séparateur",
        (_, "heightMm") => "Hauteur (mm)",
        _ => return None,
    })
}

/// The name of a field of a step, as a person reads it.
fn field_name(key: &str) -> String {
    let known = match key {
        "message" => "Message",
        "status" => "Statut",
        "retryAfter" => "Réessayer après (s)",
        "params" => "Valeurs jointes (le message les reprend par {nom})",
        "name" => "Nom",
        "optional" => "Optionnel",
        "repeated" => "Liste",
        "value" => "Valeur",
        "valueType" => "Type",
        "condition" => "Si",
        "key" => "Clé",
        "max" => "Maximum",
        "windowSecs" => "Fenêtre (s)",
        "shared" => "Partagé entre les instances (DragonflyDB)",
        "tenant" => "Locataire (société, compte)",
        "amount" => "Quantité",
        "limit" => "Plafond",
        "period" => "Période (UTC)",
        "wanted" => "Quantité demandée (1 par défaut)",
        "minScore" => "Score minimum (0 à 4)",
        "minLength" => "Longueur minimale (caractères)",
        "maxLength" => "Longueur maximale (caractères)",
        "sequence" => "Suite de numéros (ex. invoices)",
        "targetType" => "Type de la cible (ex. invoice)",
        "subject" => "Sujet (compte, société)",
        "properties" => "Propriétés pour les règles",
        "enabled" => "Allumé au départ",
        "rollout" => "Part au départ (0 à 100 %)",
        "variantBind" => "Variante dans",
        "target" => "Cible (identifiant)",
        "actor" => "Auteur (compte, clé, tâche)",
        "before" => "Valeurs avant",
        "after" => "Valeurs après",
        "nextCursorBind" => "Curseur de la page suivante dans",
        "start" => "Premier numéro",
        "circuit" => "Disjoncteur (échecs, fenêtre en s, ouverture en s)",
        "maxConcurrent" => "Appels simultanés au plus (cloison)",
        "concurrencyGroup" => "Groupe qui partage ces places (ex. argon2)",
        "metric" => "Mesurer sous le nom (optionnel : nombre, durée, issue ; ex. hash_password)",
        "owner" => "Propriétaire (société, compte)",
        "scopes" => "Portées (ex. orders:read)",
        "scope" => "Portée exigée",
        "expiresInSecs" => "Validité (s, vide : n’expire pas)",
        "keyIdBind" => "Identifiant de la clé dans",
        "token" => "Jeton présenté (vide : ouvre une famille)",
        "ttlSecs" => "Validité (s)",
        "subjectBind" => "Sujet de la famille dans",
        "foundBind" => "Trouvé (oui/non) dans",
        "ttlMs" => "Durée de vie (ms, plus de 0 et moins d’un mois)",
        "schema" => "Schéma",
        "onReplay" => "Si le jeton est rejoué (JSON : publish, fail)",
        "onFail" => "Si le contrôle refuse",
        "publish" => "Trace du refus",
        "keyId" => "Identifiant de la clé",
        "weakness" => "Signaler un mot de passe faible",
        "inputs" => "Textes du compte (e-mail, nom)",
        "refuseBreached" => "Refuser les mots de passe des fuites connues",
        "topic" => "Topic",
        "payload" => "Contenu",
        "table" => "Table",
        "op" => "Opération",
        "fields" => "Champs",
        "method" => "Méthode",
        "baseUrlEnv" => "Adresse du service (variable d’environnement)",
        "path" => "Chemin",
        "query" => "Paramètres d’URL",
        "headers" => "En-têtes",
        "auth" => "Authentification",
        "authEnv" => "Variable du secret",
        "authPasswordEnv" => "Variable du mot de passe",
        "authHeader" => "En-tête de la clé",
        "body" => "Corps de la requête",
        "bodyFormat" => "Format du corps",
        "timeoutSecs" => "Délai par tentative (s)",
        "retries" => "Nouvelles tentatives",
        "idempotencyKey" => "Clé d’idempotence",
        "response" => "Schéma de la réponse",
        "bind" => "Réponse dans",
        "statusBind" => "Statut HTTP dans",
        "onError" => "Si l’appel échoue",
        "errorStatus" => "Statut de l’erreur",
        "errorMessage" => "Message de l’erreur",
        "level" => "Niveau",
        "service" => "Service",
        "rpc" => "RPC",
        "args" => "Arguments",
        "into" => "Résultat dans",
        "values" => "Valeurs",
        "set" => "Modifications",
        "filters" | "where" => "Conditions",
        "joins" => "Jointures",
        "columnAs" => "Noms des champs",
        "thenBy" => "Tri secondaire",
        "orderFrom" => "Tri choisi par la requête",
        "limitFrom" => "Taille de page (depuis le flux)",
        "offset" => "Décalage (lignes sautées)",
        "cursor" => "Curseur (page suivante)",
        "totalBind" => "Total : variable (nombre de lignes)",
        "moreBind" => "Page suivante ? : variable (oui/non)",
        "lastBind" => "Dernière ligne : variable",
        "onConflict" => "Si une contrainte est violée",
        "conflict" => "Clé en conflit (mise à jour si elle existe)",
        "filter" => "Filtre calculé (colonnes comparées, agrégats)",
        "lock" => {
            "Verrou des lignes lues, jusqu’au commit (share : interdit leur modification ; update : va les écrire)"
        }
        "computed" => "Champs calculés par la base",
        "aggregates" => "Agrégats par ligne (nombre, somme… d’une autre table)",
        "children" => "Sous-listes (lignes d’une table enfant, lues en un lot)",
        "groupBy" => "Regrouper par",
        "measures" => "Mesures (count, sum, min, max, avg)",
        "dictionary" => "Lier un dictionnaire (clé → valeur)",
        "list" => "Liste (variable modifiable)",
        "fragment" => "Fragment à jouer (du service ou partagé)",
        "code" => "Code Rust",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    let mut out = String::new();
    for (i, c) in key.chars().enumerate() {
        if c.is_uppercase() {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else if i == 0 {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// A lifetime in milliseconds, in the unit a person reads it in.
fn ttl_words(ms: &str) -> String {
    let Ok(ms) = ms.trim().parse::<u64>() else {
        return format!("{ms} ms");
    };
    let units = [
        (86_400_000, "j"),
        (3_600_000, "h"),
        (60_000, "min"),
        (1_000, "s"),
    ];
    for (size, unit) in units {
        if ms >= size && ms % size == 0 {
            return format!("{} {unit}", ms / size);
        }
    }
    format!("{ms} ms")
}

const FAIL_STATUSES: [(u16, &str); 9] = [
    (400, "requête invalide"),
    (401, "non authentifié"),
    (403, "interdit"),
    (404, "introuvable"),
    (409, "conflit"),
    (422, "entité invalide"),
    (429, "trop de requêtes"),
    (500, "erreur interne"),
    (503, "indisponible"),
];

fn as_expr(text: &str) -> Option<Expr> {
    stepform::parse_expr(text)
        .ok()
        .and_then(|v| serde_json::from_value(v).ok())
}

fn hint_line(ui: &mut Ui, text: &str) {
    if !text.is_empty() {
        // The help comes from the comments of the model, cut at their width: here the line breaks where the card ends.
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        ui.add(
            egui::Label::new(
                RichText::new(text)
                    .size(11.0)
                    .line_height(Some(lh(11.0)))
                    .color(FAINT),
            )
            .wrap(),
        );
    }
}

fn field_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).color(FAINT));
}

fn kind_of(step: &Step) -> String {
    serde_json::to_value(step)
        .ok()
        .and_then(|v| v["type"].as_str().map(String::from))
        .unwrap_or_default()
}

/// `Si`: the condition as a tree of words (see `conditions`). Returns the new text when it changed.
fn condition_widget(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let start = stepform::parse_condition(text)
        .ok()
        .and_then(|v| serde_json::from_value::<Condition>(v).ok())
        .unwrap_or_else(super::conditions::default_compare);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        field_label(ui, "Si");
        super::conditions::condition_editor(app, ui, id, &start, vars)
    })
    .inner
    .and_then(|c| serde_json::to_value(&c).ok())
    .map(|v| stepform::condition_to_text(&v))
}

/// The message an assignment list fills, when it is known: the payload of a topic, the request of an RPC, the response.
fn assignment_target(p: &Project, step: &Step, key: &str, loc: &Loc) -> Option<String> {
    let v = serde_json::to_value(step).ok()?;
    match (v["type"].as_str()?, key) {
        ("publish", "payload") => p.topic(v["topic"].as_str()?).map(|t| t.message.clone()),
        ("callRpc", "request") => p
            .service(v["service"].as_str()?)?
            .rpcs
            .iter()
            .find(|r| Some(r.name.as_str()) == v["method"].as_str())
            .map(|r| r.request.clone()),
        ("cacheUpdate", "fields") => v["schema"]
            .as_str()
            .filter(|s| p.message(s).is_some())
            .map(String::from),
        ("respond", "fields") => {
            let svc = p.services.get(loc.service)?;
            match loc.flow {
                Flow::Route(i) => svc.routes.get(i).map(|r| r.response.clone()),
                Flow::Rpc(i) => svc.rpcs.get(i).map(|r| r.response.clone()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The type a `let` gives its value, to offer the fields that fit.
fn let_target(step: &Step) -> Option<Field> {
    let v = serde_json::to_value(step).ok()?;
    if v["type"] != "let" {
        return None;
    }
    let ty: FieldType = serde_json::from_value(v["valueType"].clone()).ok()?;
    let mut f = Field::new("", ty);
    f.repeated = v["repeated"].as_bool().unwrap_or(false);
    f.optional = v["optional"].as_bool().unwrap_or(false) && !f.repeated;
    Some(f)
}

/// The fields of an outbound call that mean nothing for the way it is set: the password without basic authentication, the
/// status and the message of an error when the flow goes on.
fn http_hidden(step: &Step, key: &str, all: &[(stepform::Spec, String)]) -> bool {
    if !matches!(step, Step::HttpCall { .. }) {
        return false;
    }
    let value = |k: &str| {
        all.iter()
            .find(|(s, _)| s.key == k)
            .map_or("", |(_, t)| t.as_str())
    };
    match key {
        "authEnv" => value("auth").is_empty(),
        "authPasswordEnv" => value("auth") != "basic",
        "authHeader" => value("auth") != "apiKey",
        "errorStatus" | "errorMessage" => value("onError") != "fail",
        _ => false,
    }
}

/// The fields of a step, as inputs. Any change gives the new step back, or says what is wrong.
fn form(app: &mut App, ui: &mut Ui, step: &Step, loc: &Loc, index: usize) {
    let all = stepform::to_texts(step);
    let mut texts: Vec<String> = all.iter().map(|(_, t)| t.clone()).collect();
    let p = app.project();
    let vars = vars_at(app, loc, index);
    let target = let_target(step);
    let is_fail = matches!(step, Step::Fail { .. });
    let fail_status: String = all
        .iter()
        .find(|(s, _)| s.key == "status")
        .map(|(_, t)| t.clone())
        .unwrap_or_default();
    let mut pending: Option<(usize, String)> = None;
    ui.spacing_mut().item_spacing.y = 8.0;
    // A document has a page of its own: its blocks, its pages as they will be, the settings of each block.
    if let Step::PdfDocument { id, .. } = step
        && app.page != crate::app::Page::Pdf
        && crate::widgets::button(ui, "pdfDocument", "Ouvrir l’éditeur PDF (aperçu des pages)")
            .clicked()
    {
        let (service, flow, id) = (loc.service, loc.flow, id.clone());
        app.later(move |app| super::pdfcanvas::open(app, service, flow, &id));
    }
    for (i, (spec, text)) in all.iter().enumerate() {
        if http_hidden(step, &spec.key, &all) {
            continue;
        }
        // The `Retry-After` header only means something for 429 and 503.
        if is_fail && spec.key == "retryAfter" && !matches!(fail_status.as_str(), "429" | "503") {
            continue;
        }
        // Joins, extra sorts and pages are for a read: an insert, an update or a delete does not show them.
        // A count keeps the joins (it counts what a select would read), nothing else of that.
        if matches!(step, Step::Sql { op, .. } if *op != sb_model::SqlOp::Select
                && !(matches!(op, sb_model::SqlOp::Count | sb_model::SqlOp::Aggregate) && spec.key == "joins"))
            && matches!(
                spec.key.as_str(),
                "joins"
                    | "thenBy"
                    | "orderFrom"
                    | "limitFrom"
                    | "offset"
                    | "cursor"
                    | "totalBind"
                    | "moreBind"
                    | "lastBind"
            )
        {
            continue;
        }
        // Computed fields, aggregates per row and children shape the rows of a select; groups and measures are an
        // aggregate's.
        if let Step::Sql { op, .. } = step {
            let hidden = match spec.key.as_str() {
                "computed" | "aggregates" | "children" | "lock" => *op != sb_model::SqlOp::Select,
                "filter" => !matches!(
                    op,
                    sb_model::SqlOp::Select | sb_model::SqlOp::Count | sb_model::SqlOp::Aggregate
                ),
                "groupBy" | "measures" | "dictionary" => *op != sb_model::SqlOp::Aggregate,
                "onConflict" => matches!(
                    op,
                    sb_model::SqlOp::Select | sb_model::SqlOp::Count | sb_model::SqlOp::Aggregate
                ),
                "columns" | "orderBy" | "limit" | "missing" | "columnAs" => {
                    *op == sb_model::SqlOp::Aggregate
                }
                _ => false,
            };
            if hidden {
                continue;
            }
        }
        // The key to conflict on is for an upsert only.
        if spec.key == "conflict"
            && !matches!(
                step,
                Step::Sql {
                    op: sb_model::SqlOp::Upsert,
                    ..
                }
            )
        {
            continue;
        }
        let fid = ui.make_persistent_id(("step-field", step.id(), &spec.key));
        // `code` is the Rust of a raw step, but the machine code of the answer for a refusal.
        let name = if is_fail && spec.key == "code" {
            "Code d’erreur".to_string()
        } else if spec.key == "maxConcurrent" && step.work_limit().is_some() {
            // Not the bulkhead of a call: the work is local, the next ones wait their turn.
            "En même temps au plus (les suivants attendent)".to_string()
        } else if let Some(name) = pdf_field_name(&kind_of(step), &spec.key) {
            name.to_string()
        } else {
            field_name(&spec.key)
        };
        // A structure is edited with widgets (and a schema picked in a list), never typed as JSON. The assignments of a
        // schema keep their own editor.
        let by_schema = matches!(spec.kind, Kind::Assignments)
            && assignment_target(&p, step, &spec.key, loc).is_some();
        if !by_schema
            && let Some(done) = super::stepjson::structured(
                app,
                ui,
                fid,
                &name,
                step,
                loc.service,
                spec,
                text,
                &vars,
            )
        {
            if let Some(v) = done {
                pending = Some((i, v));
            }
            hint_line(ui, &spec.help);
            continue;
        }
        match &spec.kind {
            Kind::Bool => {
                if let Some(on) = widgets::check(ui, text == "true", &name) {
                    pending = Some((i, on.to_string()));
                }
                hint_line(ui, &spec.help);
                continue;
            }
            Kind::Condition => {
                if let Some(v) = condition_widget(app, ui, fid, text, &vars) {
                    pending = Some((i, v));
                }
                hint_line(ui, &spec.help);
                continue;
            }
            _ => {}
        }
        field_label(ui, &name);
        match &spec.kind {
            Kind::Number if is_fail && spec.key == "status" => {
                let words: Vec<String> = FAIL_STATUSES
                    .iter()
                    .map(|(c, w)| format!("{c} · {w}"))
                    .collect();
                let now = FAIL_STATUSES
                    .iter()
                    .find(|(c, _)| c.to_string() == *text)
                    .map_or(text.clone(), |(c, w)| format!("{c} · {w}"));
                if let Some(v) = super::assignments::pick(ui, fid, &now, &words, f32::MAX) {
                    pending = Some((i, v.split(' ').next().unwrap_or("400").to_string()));
                }
            }
            Kind::Choice(words) => {
                // An optional choice can be taken back: `—` empties the field.
                let mut options = words.clone();
                if spec.optional {
                    options.insert(0, "—".to_string());
                }
                if let Some(v) = super::assignments::pick(ui, fid, text, &options, f32::MAX) {
                    pending = Some((i, if v == "—" { String::new() } else { v }));
                }
            }
            Kind::Type => {
                let mut options: Vec<String> =
                    stepform::SCALARS.iter().map(|s| (*s).to_string()).collect();
                options.extend(p.messages.iter().map(|m| m.name.clone()));
                if let Some(v) = super::assignments::pick(ui, fid, text, &options, f32::MAX) {
                    pending = Some((i, v));
                }
            }
            Kind::Expr => {
                let current = as_expr(text);
                // The rows of a PDF table come from a list, whatever it is made of.
                let any_list =
                    (matches!(step, Step::PdfTable { .. }) && spec.key == "rows").then(|| {
                        let mut f = Field::new("", FieldType::Message { name: "*".into() });
                        f.repeated = true;
                        f
                    });
                let target = any_list
                    .as_ref()
                    .or(target.as_ref().filter(|_| spec.key == "value"));
                if let Some(e) =
                    expr_editor(app, ui, fid, target, spec.optional, current.as_ref(), &vars)
                {
                    pending = Some((
                        i,
                        e.and_then(|e| serde_json::to_value(e).ok())
                            .map(|v| stepform::expr_to_text(&v))
                            .unwrap_or_default(),
                    ));
                }
            }
            Kind::Assignments => {
                // Without a schema, a list is a list of names and values (handled above, `stepjson`).
                if let Some(message) = assignment_target(&p, step, &spec.key, loc) {
                    let list: Vec<Assignment> = stepform::parse_assignments(text)
                        .ok()
                        .and_then(|v| serde_json::from_value(v).ok())
                        .unwrap_or_default();
                    if let Some(change) = assignments(app, ui, fid, &message, &list, &vars) {
                        let mut next = list.clone();
                        change(&mut next);
                        pending = Some((
                            i,
                            stepform::assignments_to_text(
                                &serde_json::to_value(&next).unwrap_or_default(),
                            ),
                        ));
                    }
                }
            }
            // Never typed by hand: a field of this shape needs its own widgets (`stepjson`) or a schema.
            Kind::Json => hint_line(
                ui,
                "Ce champ se règle par un schéma ou dans le fichier du projet, pas en JSON saisi à la main.",
            ),
            Kind::Number | Kind::Text | Kind::Words => {
                let hint = if is_fail && spec.key == "code" {
                    "ex. STOCK_INSUFFISANT"
                } else {
                    ""
                };
                if let Some(v) =
                    commit_entry(ui, fid, text, !matches!(spec.kind, Kind::Text), hint, true)
                {
                    pending = Some((i, v));
                }
                if is_fail
                    && spec.key == "code"
                    && let Some(why) = sb_model::error_code_problem(text)
                    && !text.is_empty()
                {
                    ui.label(
                        RichText::new(format!("E_ERROR_CODE : {why}"))
                            .size(11.0)
                            .color(Color32::from_rgb(0xe8, 0x6a, 0x6a)),
                    );
                }
            }
            Kind::Bool | Kind::Condition => {}
        }
        hint_line(ui, &spec.help);
    }
    if let Some((i, v)) = pending {
        texts[i] = v;
        match stepform::from_texts(step, &texts) {
            Ok(new) => {
                let loc = loc.clone();
                app.edit(move |p| {
                    if let Some(slot) = list_mut(p, &loc).and_then(|l| l.get_mut(index)) {
                        *slot = new;
                    }
                });
            }
            Err(e) => app.say(&e),
        }
    }
}

/// The blocks that can be added, in the order of the web version.
const ORDER: [&str; 72] = [
    "publish",
    "publishLive",
    "liveGrants",
    "sessionTrace",
    "sessionRevoke",
    "sql",
    "httpCall",
    "callRpc",
    "branch",
    "forEach",
    "let",
    "assign",
    "log",
    "respond",
    "fail",
    "requirePermission",
    "rateLimit",
    "checkQuota",
    "meter",
    "nextNumber",
    "audit",
    "auditRead",
    "flag",
    "verifyChallenge",
    "verifyHmac",
    "signJwt",
    "verifyJwt",
    "jwks",
    "totpGenerate",
    "totpVerify",
    "recoveryCodes",
    "recoveryCodeUse",
    "passkeyRegisterStart",
    "passkeyRegisterFinish",
    "passkeyLoginStart",
    "passkeyLoginFinish",
    "imageSniff",
    "xlsxRead",
    "objectPut",
    "objectGet",
    "objectPresignGet",
    "objectPresignPut",
    "objectDelete",
    "pdfDocument",
    "pdfText",
    "pdfColumns",
    "pdfTable",
    "pdfFields",
    "pdfImage",
    "pdfSeparator",
    "pdfRender",
    "encrypt",
    "decrypt",
    "passwordStrength",
    "apiKeyCreate",
    "apiKeyVerify",
    "apiKeyRevoke",
    "refreshRotate",
    "refreshRevoke",
    "cacheGet",
    "cacheSet",
    "cacheUpdate",
    "cacheDelete",
    "searchPut",
    "searchDelete",
    "searchQuery",
    "hashPassword",
    "verifyPassword",
    "randomToken",
    "sha256",
    "include",
    "code",
];

/// What a block does, under its name in the list of blocks.
fn hint(kind: &str) -> &'static str {
    match kind {
        "log" => "Écrire une ligne de log",
        "let" => "Calculer et nommer une valeur",
        "assign" => {
            "Donner une nouvelle valeur à une variable cochée « modifiable » (dans une condition, une boucle)"
        }
        "publish" => "Mis en file (outbox) avec la transaction, puis envoyé sur le topic",
        "publishLive" => {
            "Événement temps réel (SSE), envoyé après le commit, à un compte ou à une permission"
        }
        "liveGrants" => {
            "Prévient le service temps réel que les droits d’un compte ont changé : ses flux adoptent les nouvelles permissions, ou se ferment si on n’en donne pas"
        }
        "sessionTrace" => {
            "Écrit la trace d’une session (compte, société, durée du jeton) que le service temps réel lit : ses flux vivent tant qu’elle existe"
        }
        "sessionRevoke" => {
            "Révoque la trace d’une session (déconnexion, jeton de renouvellement révoqué) : ses flux se ferment tout de suite et ne peuvent pas se rouvrir"
        }
        "callRpc" => "Appeler un autre service en gRPC",
        "httpCall" => {
            "Stripe, Twilio, toute API REST : adresse et secrets dans l’environnement, corps JSON ou formulaire, réessais et clé d’idempotence. Tourne dans la transaction : délai court"
        }
        "branch" => "Si … alors … sinon …",
        "forEach" => {
            "Répéter des étapes pour chaque élément d’une liste (les lignes d’un SQL, un champ répété)"
        }
        "respond" => "Renvoyer la réponse du RPC",
        "signJwt" => {
            "Access token Ed25519 (EdDSA) : vos claims, plus émetteur, émission et expiration"
        }
        "verifyJwt" => {
            "Signature, émetteur et expiration ; les claims lus comme un schéma. Sinon 401"
        }
        "jwks" => {
            "Le JWKS : les clés publiques qui permettent de vérifier un jeton, jamais la graine"
        }
        "totpGenerate" => "Secret TOTP chiffré à stocker, URI otpauth:// pour le QR code",
        "totpVerify" => "Fenêtre ±30 s, un code ne sert qu’une fois (anti-rejeu). Sinon 401",
        "recoveryCodes" => {
            "XXXXX-XXXXX, à montrer une fois ; seules leurs empreintes sont stockées"
        }
        "recoveryCodeUse" => "Valable une seule fois, avec ou sans tiret. Sinon 401",
        "passkeyRegisterStart" => {
            "Un défi pour le navigateur (WebAuthn) ; le compte est déjà authentifié"
        }
        "passkeyRegisterFinish" => {
            "Vérifie la réponse de l’appareil, une seule fois, et stocke la passkey. Sinon 400"
        }
        "passkeyLoginStart" => {
            "Un défi pour les passkeys du compte, ou sans compte : l’appareil propose les siennes. Sans passkey : 401"
        }
        "passkeyLoginFinish" => "Vérifie la réponse et donne le compte. Sinon 401",
        "imageSniff" => {
            "PNG ou JPEG d’après les premiers octets, jamais le Content-Type du client ; pas de SVG. Sinon 400"
        }
        "xlsxRead" => {
            "Une feuille d’un .xlsx en base64, vers une liste : un tableau (un élément par ligne) ou un tableau croisé (un élément par case remplie, avec ses libellés, ses en-têtes et sa position). Taille décompressée et nombre de cases limités. Sinon 400"
        }
        "objectPut" => {
            "Dans un bucket privé (S3 : Garage, MinIO ou AWS). L’objet d’abord, la base ensuite"
        }
        "objectGet" => "En base64 ; rien s’il n’existe pas. Stockage injoignable : 503",
        "objectPresignGet" => {
            "Le front lit l’objet directement (stockage ou CDN) : rien ne transite par l’API. Durée limitée"
        }
        "objectPresignPut" => {
            "Le front envoie le fichier directement au stockage : type et taille sont signés. Durée limitée"
        }
        "objectDelete" => "La base d’abord, l’objet ensuite. Un objet absent n’est pas une erreur",
        "pdfDocument" => {
            "Commence une facture, un avoir, un devis : format, marges, mentions en pied de page, numéros de page. Les blocs PDF suivants s’y ajoutent de haut en bas"
        }
        "pdfText" => {
            "Un titre, une adresse, une phrase : taille, gras, alignement, couleur. Passe à la ligne tout seul"
        }
        "pdfColumns" => {
            "Deux textes côte à côte : le vendeur et le client, les références et l’adresse"
        }
        "pdfTable" => {
            "Une ligne par élément d’une liste (les lignes d’une facture) ; l’en-tête est répété sur chaque page"
        }
        "pdfFields" => {
            "Total HT, TVA, Total TTC : des lignes libellé et valeur, dans un bloc à droite"
        }
        "pdfImage" => "Un logo, une signature : PNG ou JPEG en base64, largeur en millimètres",
        "pdfSeparator" => {
            "De l’espace entre deux blocs, un trait sur la largeur, ou la suite sur une nouvelle page"
        }
        "pdfRender" => {
            "Le fichier PDF en base64 : à stocker (« Stocker un objet », type application/pdf) ou à renvoyer"
        }
        "encrypt" => "AES-256-GCM, pour ce qui est stocké (un secret TOTP, un jeton)",
        "decrypt" => "Le texte qu’un bloc « Chiffrer » a scellé",
        "verifyHmac" => {
            "Webhook signé (HMAC-SHA256 du corps brut), sans session : toujours la première étape"
        }
        "rateLimit" => {
            "Au-delà de N essais par fenêtre : 429 et Retry-After. Option : compte partagé entre les réplicas"
        }
        "verifyChallenge" => {
            "Preuve de travail (ALTCHA) : refuse en 400 sans solution valide. Première étape d’un formulaire public ; le service doit servir un défi"
        }
        "flag" => {
            "Vrai ou faux pour un sujet (compte, société) : déploiement progressif stable, règles sur des propriétés, variantes. Se règle par SQL, sans redéployer"
        }
        "audit" => {
            "Qui a fait quoi à quoi, avec les valeurs avant et après, dans la transaction du flux : la trace et le changement vont ensemble. Journal en ajout seul"
        }
        "auditRead" => {
            "Le journal d’une société, le plus récent d’abord, par pages et curseur. Demande le schéma API AuditEntry"
        }
        "nextNumber" => {
            "Numéros qui se suivent sans trou (factures) : repris si le flux échoue. À placer juste avant l’écriture : les flux de la même suite s’attendent"
        }
        "meter" => {
            "Ajoute une consommation (appels, sièges, Mo) pour un locataire, dans la transaction. Une clé d’idempotence évite le double compte"
        }
        "checkQuota" => {
            "Au-delà du plafond de la période : 429 et Retry-After. À placer avant le bloc « Compter », dans la même route"
        }
        "apiKeyCreate" => {
            "Pour un client machine : sbk_<id>_<secret>, le secret n’est stocké que haché et montré une seule fois, dans la réponse"
        }
        "apiKeyVerify" => {
            "Authentifie par clé : 401 identique quelle que soit la raison, 403 sans la portée demandée. Première étape d’une route machine"
        }
        "apiKeyRevoke" => {
            "Révoque une clé (404 si inconnue ou déjà révoquée) ; avec un propriétaire, seulement les siennes"
        }
        "refreshRotate" => {
            "Jeton à usage unique, par famille : sans jeton, ouvre une famille (connexion) ; avec le jeton présenté, le tourne. Un jeton déjà tourné révoque la famille (401)"
        }
        "cacheGet" => {
            "Lit un objet gardé par « Écrire en cache » ; absent, expiré ou cache injoignable : non trouvé, et le flux lit la base"
        }
        "cacheSet" => {
            "Garde un objet (une variable d’un schéma d’API) sous une clé, pour une durée de plus de 0 ms et de moins d’un mois. Écrit après le commit"
        }
        "cacheUpdate" => {
            "Change seulement les champs donnés d’un objet en cache, garde les autres et son expiration ; rien si l’objet n’y est plus. Après le commit"
        }
        "cacheDelete" => {
            "Purge un objet du cache (invalidation) : la lecture suivante le reprend en base. Après le commit"
        }
        "searchPut" => {
            "Garde un document dans un index de recherche du service (Meilisearch) ; remplace celui de même clé. Mis en file dans la transaction, envoyé après le commit, même si Meilisearch est absent un moment"
        }
        "searchDelete" => {
            "Retire un document d’un index de recherche, par sa clé. Mis en file dans la transaction, comme l’indexation"
        }
        "searchQuery" => {
            "Cherche dans un index : les documents qui correspondent au texte (fautes de frappe tolérées, le meilleur d’abord), filtrés sur des champs « filterable ». Filtrez toujours sur le tenant. Meilisearch absent : 503"
        }
        "refreshRevoke" => {
            "Déconnexion : révoque toute la famille du jeton présenté. Sans erreur si le jeton est inconnu, expiré ou déjà révoqué ; avec un sujet, seulement ses propres familles"
        }
        "passwordStrength" => {
            "Refuse en 400 un mot de passe trop facile à deviner (zxcvbn), et, en option, ceux des fuites connues. Avant « Hacher »"
        }
        "hashPassword" => "argon2id, hors du runtime async : le texte à stocker",
        "verifyPassword" => "Vrai ou faux ; un compte inconnu coûte le même temps",
        "randomToken" => "256 bits en hexadécimal : session, e-mail, réinitialisation",
        "sha256" => "Ce qu’on stocke d’un jeton, en hexadécimal",
        "requirePermission" => {
            "Refuse l’appel (403 par défaut) si la liste de permissions du jeton ne contient pas la permission demandée"
        }
        "fail" => "Arrêter la route avec un statut d’erreur HTTP (400, 401, 404, 429…)",
        "sql" => "Lire, insérer, modifier ou supprimer dans une table du service",
        "include" => "Rejouer ici les étapes d’un fragment du service",
        "code" => "Insérer du Rust écrit à la main",
        _ => "",
    }
}

/// The blocks that make sense at this place: a response only where there is one, the errors of HTTP on a route…
fn allowed(app: &App, list: &[Step], loc: &Loc) -> Vec<&'static str> {
    let has_response = matches!(loc.flow, Flow::Route(_) | Flow::Rpc(_));
    // A fragment is played by routes: it can refuse like one (the guards of a route are its main use).
    let http = matches!(
        loc.flow,
        Flow::Route(_) | Flow::Fragment(_) | Flow::Shared(_)
    );
    let has_signature = list.iter().any(|x| matches!(x, Step::VerifyHmac { .. }));
    let has_realtime = app
        .project()
        .services
        .iter()
        .any(|x| x.kind == sb_model::ServiceKind::Realtime);
    // The signature is checked before the body is read: the first step of the route itself, once.
    let allow_signature = http && loc.nest.is_empty() && !has_signature;
    ORDER
        .into_iter()
        .filter(|t| match *t {
            "publishLive" | "liveGrants" | "sessionTrace" | "sessionRevoke" => has_realtime,
            "respond" => has_response,
            "fail" | "requirePermission" | "rateLimit" | "checkQuota" | "verifyChallenge"
            | "passwordStrength" | "verifyJwt" | "imageSniff" | "xlsxRead" | "totpVerify"
            | "recoveryCodeUse" | "refreshRotate" | "refreshRevoke" => http,
            t if t.starts_with("passkey") => http,
            "verifyHmac" => allow_signature,
            _ => true,
        })
        .collect()
}

/// Adds a block of this kind at the end of the list, open so that it can be filled in place.
fn add_kind(app: &mut App, loc: &Loc, kind: &str) {
    let id = new_id();
    match stepform::blank(kind, &id) {
        Ok(step) => {
            app.open.insert(format!("step/{id}"));
            let (loc, first) = (loc.clone(), kind == "verifyHmac");
            app.edit(move |p| {
                if let Some(list) = list_mut(p, &loc) {
                    if first {
                        list.insert(0, step);
                    } else {
                        list.push(step);
                    }
                }
            });
        }
        Err(e) => app.say(&e),
    }
}

/// A rounded rectangle as a closed path, for the dashed outline.
fn outline(rect: Rect, r: f32) -> Vec<Pos2> {
    let mut points = vec![];
    let corners = [
        (rect.right_top() + Vec2::new(-r, r), -90.0_f32),
        (rect.right_bottom() + Vec2::new(-r, -r), 0.0),
        (rect.left_bottom() + Vec2::new(r, -r), 90.0),
        (rect.left_top() + Vec2::new(r, r), 180.0),
    ];
    for (c, start) in corners {
        for k in 0..=6 {
            let a = (start + 15.0 * k as f32).to_radians();
            points.push(c + Vec2::new(a.cos(), a.sin()) * r);
        }
    }
    points.push(points[0]);
    points
}

/// A key for a list of steps, to remember whether the picker under it is open.
fn loc_key(loc: &Loc) -> String {
    let flow = match loc.flow {
        Flow::Rpc(i) => format!("rpc{i}"),
        Flow::Route(i) => format!("route{i}"),
        Flow::Consumer(i) => format!("consumer{i}"),
        Flow::Job(i) => format!("job{i}"),
        Flow::Fragment(i) => format!("fragment{i}"),
        Flow::Shared(i) => format!("shared{i}"),
    };
    let nest: Vec<String> = loc
        .nest
        .iter()
        .map(|(o, i)| format!("{}{i}", if *o { "o" } else { "t" }))
        .collect();
    format!("{}/{flow}/{}", loc.service, nest.join("."))
}

/// The dashed button, and under it, once opened, every block in a grid of two columns (no dialog).
fn dashed_add(app: &mut App, ui: &mut Ui, list: &[Step], loc: &Loc) {
    let key = ui.make_persistent_id(("add-step", loc_key(loc)));
    // `SB_OPEN_ADD` (screenshots): the grid of blocks open.
    let mut open = ui
        .data(|d| d.get_temp::<bool>(key))
        .unwrap_or_else(|| std::env::var_os("SB_OPEN_ADD").is_some());
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    let (line, text) = if r.hovered() {
        (ACCENT, ACCENT)
    } else {
        (BORDER_STRONG, MUTED)
    };
    if r.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), alpha(ACCENT, 15));
    }
    ui.painter().extend(Shape::dashed_line(
        &outline(rect.shrink(0.5), 10.0),
        Stroke::new(1.0, line),
        4.0,
        3.0,
    ));
    let galley = ui
        .painter()
        .layout_no_wrap("Ajouter une étape".into(), prop(BASE), text);
    let total = 14.0 + 6.0 + galley.size().x;
    let left = rect.center().x - total / 2.0;
    icons::paint(
        ui,
        "plus",
        Rect::from_center_size(egui::pos2(left + 7.0, rect.center().y), Vec2::splat(14.0)),
        text,
    );
    ui.painter().galley(
        egui::pos2(left + 20.0, rect.center().y - galley.size().y / 2.0),
        galley,
        text,
    );
    if r.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(key, open));
    }
    if !open {
        return;
    }
    let kinds = allowed(app, list, loc);
    let gap = 6.0;
    let cell_w = (ui.available_width() - gap) / 2.0;
    for pair in kinds.chunks(2) {
        // Both cells of a row have the height of the taller one.
        let cells: Vec<_> = pair
            .iter()
            .map(|kind| {
                let wrap = cell_w - 20.0 - 24.0 - 8.0;
                let name = ui
                    .painter()
                    .layout(title(kind).into(), prop(BASE), TEXT, wrap);
                let what = ui
                    .painter()
                    .layout(hint(kind).into(), prop(XS), MUTED, wrap);
                (*kind, name, what)
            })
            .collect();
        let h = cells
            .iter()
            .map(|(_, n, w)| (n.size().y + w.size().y).max(24.0) + 16.0)
            .fold(0.0, f32::max);
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        for (n, (kind, name, what)) in cells.into_iter().enumerate() {
            let cell = Rect::from_min_size(
                row.min + Vec2::new(n as f32 * (cell_w + gap), 0.0),
                Vec2::new(cell_w, h),
            );
            let r = ui
                .interact(cell, key.with(("cell", kind)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let hot = r.hovered();
            ui.painter().rect(
                cell,
                CornerRadius::same(9),
                if hot { RAISED } else { PANEL2 },
                Stroke::new(1.0, if hot { ACCENT } else { BORDER }),
                egui::StrokeKind::Inside,
            );
            let (_, _, color) = tone(kind);
            icons::paint(
                ui,
                kind,
                Rect::from_center_size(
                    egui::pos2(cell.left() + 10.0 + 12.0, cell.center().y),
                    Vec2::splat(18.0),
                ),
                color,
            );
            let x = cell.left() + 10.0 + 24.0 + 8.0;
            let y = cell.center().y - (name.size().y + what.size().y) / 2.0;
            let below = y + name.size().y;
            ui.painter().galley(egui::pos2(x, y), name, TEXT);
            ui.painter().galley(egui::pos2(x, below), what, MUTED);
            if r.clicked() {
                add_kind(app, loc, kind);
            }
        }
    }
}

fn step_card(app: &mut App, ui: &mut Ui, step: &Step, loc: &Loc, i: usize, len: usize) {
    let kind = kind_of(step);
    let (bg, bg_alpha, color) = tone(&kind);
    let id = format!("step/{}", step.id());
    let open = app.open.contains(&id) || std::env::var_os("SB_OPEN_ALL").is_some();
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            // The head: chevron, tinted icon, name, summary; up, down and delete on the right.
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
            let buttons = usize::from(i > 0) + usize::from(i + 1 < len) + 1;
            let toggle_rect = Rect::from_min_max(
                rect.min,
                egui::pos2(rect.right() - 4.0 - 26.0 * buttons as f32 - 2.0, rect.max.y),
            );
            let toggle = ui
                .interact(
                    toggle_rect,
                    ui.make_persistent_id(("toggle", &id)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if toggle.hovered() {
                ui.painter().rect_filled(
                    toggle_rect,
                    CornerRadius {
                        nw: 10,
                        sw: if open { 0 } else { 10 },
                        ne: 0,
                        se: 0,
                    },
                    alpha(RAISED, 100),
                );
            }
            let cy = rect.center().y;
            icons::paint(
                ui,
                if open { "down" } else { "right" },
                Rect::from_center_size(egui::pos2(rect.left() + 15.0, cy), Vec2::splat(14.0)),
                FAINT,
            );
            let badge =
                Rect::from_center_size(egui::pos2(rect.left() + 42.0, cy), Vec2::splat(24.0));
            ui.painter()
                .rect_filled(badge, CornerRadius::same(7), alpha(bg, bg_alpha));
            icons::paint(
                ui,
                &kind,
                Rect::from_center_size(badge.center(), Vec2::splat(14.0)),
                color,
            );
            let name = ui
                .painter()
                .layout_no_wrap(title(&kind).into(), semibold(BASE), TEXT);
            let x = badge.right() + 8.0;
            let name_w = name.size().x;
            ui.painter()
                .galley(egui::pos2(x, cy - name.size().y / 2.0), name, TEXT);
            let sx = x + name_w + 8.0;
            let room = toggle_rect.right() - 8.0 - sx;
            if room > 20.0 {
                let mut job = egui::text::LayoutJob::single_section(
                    summary(step, &kind),
                    egui::TextFormat::simple(prop(SM), MUTED),
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: room,
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('…'),
                };
                let g = ui.painter().layout_job(job);
                ui.painter()
                    .galley(egui::pos2(sx, cy - g.size().y / 2.0), g, MUTED);
            }
            if toggle.clicked() {
                if open {
                    app.open.remove(&id);
                } else {
                    app.open.insert(id.clone());
                }
            }
            // The buttons, from the right: delete, down, up.
            let mut right = rect.right() - 4.0;
            let mut button = |ui: &mut Ui, icon: &str, tip: &str, danger: bool| {
                let r = Rect::from_min_size(egui::pos2(right - 26.0, cy - 13.0), Vec2::splat(26.0));
                right -= 26.0;
                ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
                    icon_btn(ui, icon, tip, danger).clicked()
                })
                .inner
            };
            if button(ui, "trash", "Supprimer l’étape", true) {
                let l = loc.clone();
                app.edit(move |p| {
                    if let Some(v) = list_mut(p, &l).filter(|v| i < v.len()) {
                        v.remove(i);
                    }
                });
            }
            if i + 1 < len && button(ui, "down", "Descendre", false) {
                step_move(app, loc, i, i + 1);
            }
            if i > 0 && button(ui, "up", "Monter", false) {
                step_move(app, loc, i, i - 1);
            }
            if !open {
                return;
            }
            ui.painter()
                .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, BORDER));
            Frame::new()
                .fill(alpha(CODE_BG, 115))
                .inner_margin(Margin {
                    left: 12,
                    right: 12,
                    top: 4,
                    bottom: 12,
                })
                .corner_radius(CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: 10,
                    se: 10,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 8.0;
                    form(app, ui, step, loc, i);
                    let sides: Option<Vec<(&str, bool, &Vec<Step>)>> = match step {
                        Step::Branch {
                            then, otherwise, ..
                        } => Some(vec![("ALORS", false, then), ("SINON", true, otherwise)]),
                        Step::ForEach { steps, .. } => Some(vec![("POUR CHAQUE", false, steps)]),
                        _ => None,
                    };
                    if let Some(sides) = sides {
                        for (name, side, list) in sides {
                            let r = Frame::new()
                                .inner_margin(Margin {
                                    left: 12,
                                    right: 0,
                                    top: 0,
                                    bottom: 0,
                                })
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(name)
                                            .size(11.0)
                                            .semibold()
                                            .extra_letter_spacing(0.9)
                                            .color(hex(0xff8fb8)),
                                    );
                                    steps_box(app, ui, list, &loc.inside_pub(side, i));
                                });
                            let rc = r.response.rect;
                            ui.painter().vline(
                                rc.left() + 3.0,
                                rc.y_range(),
                                Stroke::new(2.0, alpha(hex(0xff66a0), 102)),
                            );
                        }
                    }
                });
        });
}

/// A list of steps: the cards, then a dashed button to add one.
pub fn steps_box(app: &mut App, ui: &mut Ui, list: &[Step], loc: &Loc) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        if list.is_empty() && !loc.nest.is_empty() {
            super::common::empty(ui, "Aucune étape pour l’instant.");
        }
        for (i, step) in list.iter().enumerate() {
            step_card(app, ui, step, loc, i, list.len());
        }
        dashed_add(app, ui, list, loc);
    });
}

/// Gives a step an id of its own (for a copy).
#[allow(dead_code)]
pub fn fresh_id() -> String {
    new_id()
}
