//! Serializable description of a project. This is the document the visual editor
//! edits, the file saved on disk, and the input of the code generator.
//!
//! The JSON representation is camelCase so the TypeScript side can use it as is.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 2: topics declare their `producers` (before, a producer was whatever had a Publish step).
/// 3: schemas have a `kind` (event, proto or api).
/// 4: a field of an API schema is required unless it is `lenient` (before, an absent field took its default).
pub const SCHEMA_VERSION: u32 = 4;

/// The JSON Schema of a project file, derived from the types themselves so that it cannot drift
/// from what the editor and the generator accept. Doc comments become descriptions.
pub fn json_schema() -> Value {
    serde_json::to_value(schemars::schema_for!(Project)).expect("a schema is JSON")
}

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub name: String,
    #[serde(default)]
    pub outbox: OutboxConfig,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub topics: Vec<Topic>,
    #[serde(default)]
    pub services: Vec<Service>,
    /// How the project runs in containers from the Infra page: resources, admin interfaces, reverse proxy.
    #[serde(default, skip_serializing_if = "crate::pods::PodsConfig::is_default")]
    pub pods: crate::pods::PodsConfig,
    /// Whether the services answer with their own OpenAPI document, and where.
    #[serde(default, skip_serializing_if = "OpenApiConfig::is_default")]
    pub openapi: OpenApiConfig,
    /// Sequences of steps shared by every service (check the token, require a role...): an `include` step of any
    /// service plays them, like a fragment of its own. Each service gets its own copy of the steps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fragments: Vec<Fragment>,
    /// Where the measures of the steps that have a `metric` go.
    #[serde(default, skip_serializing_if = "MetricsConfig::is_default")]
    pub metrics: MetricsConfig,
    /// How the services say that a field of a request is refused.
    #[serde(default, skip_serializing_if = "ValidationConfig::is_default")]
    pub validation: ValidationConfig,
    /// Named groups of services and topics, drawn as frames on the canvas (`Auth`, `Workspace`...). A service may be in
    /// several. Nothing generated depends on them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub domains: Vec<crate::Domain>,
}

/// What the services answer when a field of a request breaks a rule, and what the editor says about the fields that have none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ValidationConfig {
    /// The language of the messages of the rules. Setting it also gives the 400 its full form: `code` (`CHAMP_INVALIDE`) and
    /// `fields`, every refused field with its path, its rule and the parameters of the rule, next to `error`. A project that
    /// uses a rule newer than `vatNumber`, `normalize` or `ruleMessages` has that form too, in English unless told otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<Language>,
    /// Warns (`W_TEXT_UNBOUNDED`) about the text fields a client sends that no rule limits in length.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub warn_unbounded_text: bool,
}

impl ValidationConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    Fr,
    En,
}

/// Where the services send what their measured steps tell (a step is measured when it has a `metric` name): each run
/// counts in `sb_step_runs_total{service, step, outcome}` (`ok`: the flow went on; `stopped`: the step ended it, by an
/// error, a refusal or a response) and its duration in `sb_step_duration_seconds{service, step}`. Several exporters can
/// be on at once; with none, nothing is measured. The addresses are those of the deployment, read from the environment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MetricsConfig {
    #[serde(default)]
    pub exporters: Vec<MetricsExporter>,
}

impl MetricsConfig {
    pub fn is_default(&self) -> bool {
        self.exporters.is_empty()
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MetricsExporter {
    /// The service answers `GET /metrics` in the Prometheus text format, on a port of its own (`METRICS_PORT`).
    Prometheus,
    /// The service pushes its metrics in OTLP/HTTP (JSON) to `OTEL_EXPORTER_OTLP_ENDPOINT`, every
    /// `OTEL_METRIC_EXPORT_INTERVAL` milliseconds: an OpenTelemetry collector, or any backend that speaks OTLP.
    Otlp,
    /// The service pushes one line per run to Loki (`LOKI_URL`), labelled by service and step: durations and
    /// outcomes are then queried with LogQL.
    Loki,
}

/// A challenge in the manner of [ALTCHA](https://altcha.org): a proof of work, with no third-party service and no tracking. The
/// service answers `GET <path>` with a new challenge (`algorithm`, `challenge`, `maxnumber`, `salt`, `signature`: what the ALTCHA
/// widget reads); the widget finds the secret number whose SHA-256 with the salt is the challenge, which costs the visitor a moment
/// of computing and a robot the same moment, at the scale of its volume; the form is sent with the solution, and a
/// `verifyChallenge` step of the route checks it before anything else runs. A challenge is signed (HMAC-SHA256, key in the
/// environment variable `key_env`, the same on every replica), expires, and is accepted once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChallengeConfig {
    /// Where the challenge is served: a path of the HTTP API that no route uses.
    #[serde(default = "default_challenge_path")]
    pub path: String,
    /// The environment variable that holds the key the challenges are signed with (at least 16 characters; in production the
    /// service does not start without it).
    #[serde(default = "default_challenge_key_env")]
    pub key_env: String,
    /// The secret number is drawn in `0..=max_number`: the work asked of the visitor is about `max_number / 2` hashes.
    #[serde(default = "default_challenge_max_number")]
    pub max_number: u32,
    /// How long a challenge can be solved and sent, in seconds.
    #[serde(default = "default_challenge_ttl")]
    pub ttl_secs: u32,
}

pub const DEFAULT_CHALLENGE_PATH: &str = "/challenge";
pub const DEFAULT_CHALLENGE_KEY_ENV: &str = "CHALLENGE_HMAC_KEY";
pub const DEFAULT_CHALLENGE_MAX_NUMBER: u32 = 1_000_000;
pub const DEFAULT_CHALLENGE_TTL_SECS: u32 = 300;
/// The most work a challenge can ask for: a few seconds in a browser, more on a phone.
pub const MAX_CHALLENGE_NUMBER: u32 = 10_000_000;

fn default_challenge_path() -> String {
    DEFAULT_CHALLENGE_PATH.to_string()
}
fn default_challenge_key_env() -> String {
    DEFAULT_CHALLENGE_KEY_ENV.to_string()
}
fn default_challenge_max_number() -> u32 {
    DEFAULT_CHALLENGE_MAX_NUMBER
}
fn default_challenge_ttl() -> u32 {
    DEFAULT_CHALLENGE_TTL_SECS
}

impl Default for ChallengeConfig {
    fn default() -> Self {
        Self {
            path: default_challenge_path(),
            key_env: default_challenge_key_env(),
            max_number: default_challenge_max_number(),
            ttl_secs: default_challenge_ttl(),
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// The OpenAPI 3.1 document of each service is always written with the export; this decides whether the service
/// also serves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenApiConfig {
    /// The service answers `GET <path>` with its OpenAPI document (no authentication: it describes the API, not the data).
    #[serde(default)]
    pub serve: bool,
    /// Where it is served, a path of the HTTP API that no route uses.
    #[serde(default = "default_openapi_path")]
    pub path: String,
}

pub const DEFAULT_OPENAPI_PATH: &str = "/openapi.json";

fn default_openapi_path() -> String {
    DEFAULT_OPENAPI_PATH.to_string()
}

impl Default for OpenApiConfig {
    fn default() -> Self {
        Self {
            serve: false,
            path: default_openapi_path(),
        }
    }
}

impl OpenApiConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// How the services publish their events: every event goes through a transactional outbox, and
/// is moved to `<topic>.dlq` once it could not be published after `max_attempts` attempts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OutboxConfig {
    #[serde(default = "default_max_attempts")]
    pub max_attempts: u32,
}

pub const DEFAULT_OUTBOX_ATTEMPTS: u32 = 5;
pub const MAX_OUTBOX_ATTEMPTS: u32 = 100;

fn default_max_attempts() -> u32 {
    DEFAULT_OUTBOX_ATTEMPTS
}

impl Default for OutboxConfig {
    fn default() -> Self {
        Self {
            max_attempts: DEFAULT_OUTBOX_ATTEMPTS,
        }
    }
}

/// What a schema is for. All of them are compiled into the `contracts` crate (protobuf messages);
/// API schemas also get a JSON (de)serialization, for the HTTP routes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum MessageKind {
    /// Payload of a Kafka topic.
    Event,
    /// gRPC request/response, and the building blocks (value objects) shared by events and gRPC.
    #[default]
    Proto,
    /// Body, parameters and response of an HTTP route.
    Api,
    /// The row a SQL step reads: derived from the table and the columns it ticks, never stored in
    /// a project file, only added by [`Project::with_sql_rows`] so that the row can be typed.
    Row,
}

/// A schema: a named set of fields, see [`MessageKind`] for what it can be used for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub name: String,
    #[serde(default)]
    pub kind: MessageKind,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: FieldType,
    #[serde(default)]
    pub repeated: bool,
    /// Proto3 `optional` (presence tracking). Only meaningful for scalar fields.
    #[serde(default)]
    pub optional: bool,
    /// Protobuf field number. Must never change once events exist on a topic, so the
    /// editor assigns it once. Untagged fields are numbered by the generator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<u32>,
    /// What a request has to satisfy, checked before any step runs: by the HTTP routes for an API schema (a 400), by the RPCs
    /// for a proto schema (`invalid argument`). On text fields, and `range` on numbers; each element of a list is checked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
    /// What is done to a text before its rules are checked, so that the steps get one form of it (`trim`, `upper`, `lower`): a
    /// code or an address written in another case is then the same for a unique index or a rate limit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub normalize: Vec<Normalize>,
    /// The text to answer instead of the one of a rule, by rule (`{"range": "La quantité doit être positive"}`); `required` is
    /// the one of a field that was not sent. Written as it is, whatever the language of the project.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub rule_messages: std::collections::BTreeMap<String, String>,
    /// Where an HTTP route reads this field instead of the body or the query string: a request header or a cookie.
    /// Only on text fields of API schemas. The route always overwrites it (empty when the request lacks it), so
    /// that what a client sends in the body can never stand for a header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<RequestSource>,
    /// API schemas, in a request: an absent field takes its default value (`0`, empty text...) instead of being
    /// refused with a 400 that names it. Off by default: a field is required unless it is `optional` or lenient.
    /// Empty text is present; `null` counts as absent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lenient: bool,
    /// API schemas: the key of this field in the JSON of a request or a response, when it is not the field name
    /// (a front-end contract in camelCase, a key that is a Rust keyword such as `type`). The field keeps its name
    /// everywhere else (steps, SQL, protobuf).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json_name: Option<String>,
}

impl Field {
    /// The key of the field in JSON.
    pub fn json_key(&self) -> &str {
        self.json_name.as_deref().unwrap_or(&self.name)
    }

    pub fn new(name: impl Into<String>, ty: FieldType) -> Self {
        Self {
            name: name.into(),
            ty,
            repeated: false,
            optional: false,
            tag: None,
            rules: vec![],
            normalize: vec![],
            rule_messages: Default::default(),
            source: None,
            lenient: false,
            json_name: None,
        }
    }

    /// Whether receiving this field means doing something: a rule to check, a text to normalize.
    pub fn is_checked(&self) -> bool {
        !self.rules.is_empty() || !self.normalize.is_empty()
    }
}

/// What is done to a text before its rules are checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Normalize {
    // The spaces around it are removed. (Plain comments: see `PdfFormat`.)
    Trim,
    Upper,
    Lower,
}

impl Normalize {
    /// The name of the function of the runtime.
    pub fn as_str(self) -> &'static str {
        match self {
            Normalize::Trim => "trim",
            Normalize::Upper => "upper",
            Normalize::Lower => "lower",
        }
    }
}

/// A closed list too long to be written in a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum KnownList {
    // The active currencies of ISO 4217 (`EUR`).
    Currencies,
    // The time zones of the IANA database (`Europe/Paris`).
    TimeZones,
}

impl KnownList {
    pub fn as_str(self) -> &'static str {
        match self {
            KnownList::Currencies => "currencies",
            KnownList::TimeZones => "timeZones",
        }
    }
}

/// The longest regular expression of a `pattern` rule, in characters.
pub const MAX_PATTERN_CHARS: usize = 500;
/// The most memory a compiled `pattern` can take: what bounds the time it needs per character.
pub const MAX_PATTERN_BYTES: usize = 256 * 1024;

/// A part of an HTTP request other than its body, that fills a field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "from", rename_all = "camelCase")]
pub enum RequestSource {
    /// A request header, by name (`Authorization`, `X-Request-Id`...), whatever its case.
    Header { name: String },
    /// A cookie of the `Cookie` header, by name, percent-decoded.
    Cookie { name: String },
    /// The exact bytes of the request body, in base64 (standard alphabet), read before anything parses them: what a
    /// signed webhook was signed over, to archive byte for byte (`objectPut` takes base64; so does a text column).
    /// Routes with a body only; one field per schema.
    RawBody,
}

/// An image type `imageSniff` accepts. There is no SVG: it can carry a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ImageKind {
    Png,
    Jpeg,
}

impl ImageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ImageKind::Png => "png",
            ImageKind::Jpeg => "jpeg",
        }
    }
}

/// How `xlsxRead` reads a sheet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum XlsxLayout {
    // One header line, then one item per line, like a CSV file. (Plain comments: a doc comment on a variant would turn
    // the schema of the enum into a `oneOf` the forms cannot read.)
    #[default]
    Table,
    // Labels on the left, headers on top, one item per filled cell where they cross.
    Crosstab,
}

/// Where `xlsxRead` takes the value of a field of the item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum XlsxSource {
    // `table`: the column whose header is `name`.
    Column,
    // `crosstab`: the label column number `index` (1 is the first one), on the line of the cell.
    Label,
    // `crosstab`: the header line number `index` (1 is the first one), above the cell.
    Header,
    // `crosstab`: what the cell holds.
    Value,
    // Where the item comes from, as a spreadsheet writes it (`C3`): the cell of a crosstab, the first cell of a line of a table.
    Cell,
}

impl XlsxSource {
    pub fn as_str(self) -> &'static str {
        match self {
            XlsxSource::Column => "column",
            XlsxSource::Label => "label",
            XlsxSource::Header => "header",
            XlsxSource::Value => "value",
            XlsxSource::Cell => "cell",
        }
    }
}

/// One field of the item `xlsxRead` builds, and where its value is read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct XlsxField {
    /// A field of the schema of the item.
    pub field: String,
    pub from: XlsxSource,
    /// With `label` or `header`: which label column or header line, counted from 1 (1 when left out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
    /// With `column`: the header of the column, as the sheet writes it (`Nom du poste`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Largest `.xlsx` file `xlsxRead` takes, in bytes: what a CSV body may weigh.
pub const XLSX_MAX_BYTES: u32 = CSV_MAX_BODY_BYTES as u32;
/// What the archive of an `.xlsx` may hold once inflated, when the step does not say: 32 MiB.
pub const XLSX_DEFAULT_UNZIPPED_BYTES: u32 = 32 * 1024 * 1024;
/// The most a step may let an archive inflate to: 256 MiB.
pub const XLSX_MAX_UNZIPPED_BYTES: u32 = 256 * 1024 * 1024;
/// How many cells of the sheet are read, when the step does not say.
pub const XLSX_DEFAULT_CELLS: u32 = 200_000;
/// The most cells a step may ask to read.
pub const XLSX_MAX_CELLS: u32 = 2_000_000;
/// The most header lines or label columns a crosstab has.
pub const XLSX_MAX_HEADERS: u32 = 16;

fn default_xlsx_unzipped_bytes() -> u32 {
    XLSX_DEFAULT_UNZIPPED_BYTES
}

fn is_default_xlsx_unzipped_bytes(n: &u32) -> bool {
    *n == XLSX_DEFAULT_UNZIPPED_BYTES
}

fn default_xlsx_cells() -> u32 {
    XLSX_DEFAULT_CELLS
}

fn is_default_xlsx_cells(n: &u32) -> bool {
    *n == XLSX_DEFAULT_CELLS
}

fn is_default_xlsx_layout(l: &XlsxLayout) -> bool {
    *l == XlsxLayout::Table
}

/// The size of the pages of a PDF document.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PdfFormat {
    // 210 x 297 mm. (Plain comments: a doc comment on a variant would turn the schema of the enum into a `oneOf` the
    // forms cannot read.)
    #[default]
    A4,
    // 148 x 210 mm.
    A5,
    // 8.5 x 11 in.
    Letter,
}

/// Where a text, a cell or an image sits in the width it is given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PdfAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// What a `pdfSeparator` step puts between two blocks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PdfSeparatorKind {
    // A blank space of the height given.
    #[default]
    Space,
    // A line over the width of the page, in the middle of a space of the height given.
    Line,
    // What follows starts at the top of a new page.
    PageBreak,
}

/// A column of a `pdfTable` step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PdfColumn {
    /// The title of the column, written in bold at the top of the table and of every page it reaches.
    pub header: String,
    /// What the cell of a row holds: a plain value (a text, a number, a boolean, a uuid) read from the element of the
    /// row (`line.label`) or computed from it (`formatCents(line.total_cents, "fr")`).
    pub value: Expr,
    #[serde(default)]
    pub align: PdfAlign,
    /// The share of the width the column takes, against the sum of the columns: `3` next to `1` and `1` is three
    /// fifths of the table.
    #[serde(default = "default_pdf_weight")]
    pub weight: u32,
}

fn default_pdf_weight() -> u32 {
    1
}

fn default_pdf_margin() -> u32 {
    18
}

fn default_pdf_size() -> u32 {
    10
}

fn default_pdf_table_size() -> u32 {
    9
}

fn default_pdf_fields_width() -> u32 {
    70
}

fn default_pdf_image_width() -> u32 {
    40
}

fn default_pdf_separator_height() -> u32 {
    5
}

fn default_pdf_fields_align() -> PdfAlign {
    PdfAlign::Right
}

/// The margin of a PDF page is at most this, in millimetres: more leaves no room on an A5 page.
pub const MAX_PDF_MARGIN_MM: u32 = 40;
/// The sizes a PDF text can be written in, in points.
pub const PDF_TEXT_SIZES: std::ops::RangeInclusive<u32> = 4..=72;
/// The most columns a PDF table can have: more are unreadable on a page.
pub const MAX_PDF_COLUMNS: usize = 12;
/// The largest length of a PDF block, in millimetres: the long side of an A4 page.
pub const MAX_PDF_LENGTH_MM: u32 = 297;

/// A rule on a field: a text, or a number for `range`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub enum Rule {
    /// Between `min` and `max` **characters** (not bytes), once trimmed. The upper bound is what stops a huge
    /// password from reaching argon2.
    Length { min: u32, max: u32 },
    /// Looks like an e-mail address: `local@domain.tld`, 254 characters at most. The spaces around it are removed from
    /// the value the steps get.
    Email,
    /// A French company number: 9 digits, with a valid Luhn check digit.
    Siren,
    /// The number of an establishment of a French company: 14 digits, with a valid Luhn check digit (those of La Poste have
    /// their own check). The spaces, inside too, are removed from the value the steps get. An optional field may be empty.
    Siret,
    /// An intra-community VAT number: a country code of two letters, then 2 to 13 letters or digits. The spaces, inside too,
    /// are removed from the value the steps get; the case is kept. An optional field may be empty.
    VatNumber,
    /// A day that exists, written `YYYY-MM-DD`, from `min` to `max` (included, written the same way) when they are set. An
    /// optional field left blank reaches the steps as absent.
    Date {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<String>,
    },
    /// One of a closed list, to the letter (see `normalize` for the case): the `values`, or a `list` that is provided. An
    /// optional field may be empty.
    OneOf {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        values: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        list: Option<KnownList>,
    },
    /// A number from `min` to `max`, which are themselves refused when `exclusiveMin` or `exclusiveMax` says so, with at most
    /// `maxDecimals` decimals (float and double).
    #[serde(rename_all = "camelCase")]
    Range {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<serde_json::Number>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<serde_json::Number>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        exclusive_min: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        exclusive_max: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_decimals: Option<u32>,
    },
    /// The whole text matches a regular expression (no `^` nor `$` to write). The time it takes grows with the length of the
    /// text and nothing else: no look-around, no back-reference. An optional field may be empty.
    Pattern { pattern: String },
    /// The number of a bar code: EAN-8, UPC-A, EAN-13 or GTIN-14, with its check digit. The spaces, inside too, are removed
    /// from the value the steps get. An optional field may be empty.
    Gtin,
}

impl Rule {
    /// The same kind of rule, whatever its parameters: a field has each kind once.
    pub fn kind(&self) -> &'static str {
        match self {
            Rule::Length { .. } => "length",
            Rule::Email => "email",
            Rule::Siren => "siren",
            Rule::Siret => "siret",
            Rule::VatNumber => "vatNumber",
            Rule::Date { .. } => "date",
            Rule::OneOf { .. } => "oneOf",
            Rule::Range { .. } => "range",
            Rule::Pattern { .. } => "pattern",
            Rule::Gtin => "gtin",
        }
    }

    /// Whether checking a value also changes it (spaces removed, a blank date made absent), so that the steps get what was
    /// checked.
    pub fn cleans(&self) -> bool {
        matches!(
            self,
            Rule::Email | Rule::Siret | Rule::VatNumber | Rule::Date { .. } | Rule::Gtin
        )
    }

    /// Whether a field of this type can have the rule.
    pub fn applies_to(&self, ty: &FieldType) -> bool {
        if matches!(self, Rule::Range { .. }) {
            ty.is_number()
        } else {
            matches!(ty, FieldType::String | FieldType::Uuid)
        }
    }

    /// Whether what passes the rule has a bounded length.
    pub fn bounds_length(&self) -> bool {
        !matches!(self, Rule::Pattern { .. })
    }

    /// The rules a project could have before the answer named every field: they alone do not change it.
    fn is_first_generation(&self) -> bool {
        matches!(
            self,
            Rule::Length { .. } | Rule::Email | Rule::Siren | Rule::Siret | Rule::VatNumber
        )
    }
}

/// The text of a `pattern` rule as the services compile it: it has to match the whole value.
pub fn whole_pattern(pattern: &str) -> String {
    format!("^(?:{pattern})$")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FieldType {
    String,
    Bool,
    Int32,
    Int64,
    Float,
    Double,
    Bytes,
    Timestamp,
    /// A UUID in its text form: a `string` on the wire and in the generated Rust, but a type of its own
    /// in the editor, which checks the literals. Paths convert to and from `string` freely.
    Uuid,
    Message {
        name: String,
    },
    /// Free JSON: a value whose shape the schema does not know (an object, a list, a number, `null`). It is kept as the
    /// JSON text everywhere (a `jsonb` column, a `string` in protobuf) and written as it is in the JSON of an API schema.
    Json,
    /// A dictionary with text keys (`{ "draft": 3, "confirmed": 7 }`): the values are all of one plain type
    /// (string, uuid, bool, int32, int64, float or double). Never optional nor repeated: an empty one says there is nothing.
    #[serde(rename_all = "camelCase")]
    Map {
        value: Box<FieldType>,
    },
}

impl FieldType {
    pub fn is_message(&self) -> bool {
        matches!(self, FieldType::Message { .. })
    }

    pub fn is_integer(&self) -> bool {
        matches!(self, FieldType::Int32 | FieldType::Int64)
    }

    pub fn is_number(&self) -> bool {
        self.is_integer() || matches!(self, FieldType::Float | FieldType::Double)
    }

    /// A dictionary of `value`.
    pub fn map_of(value: FieldType) -> Self {
        FieldType::Map {
            value: Box::new(value),
        }
    }

    /// A type a dictionary can hold, a list read from a `jsonb` column can be made of.
    pub fn is_plain(&self) -> bool {
        matches!(
            self,
            FieldType::String
                | FieldType::Uuid
                | FieldType::Bool
                | FieldType::Int32
                | FieldType::Int64
                | FieldType::Float
                | FieldType::Double
        )
    }

    /// Whether a value of type `from` can fill a `to`: the same type, or `uuid` and `string`, which are both text.
    pub fn assignable_from(&self, from: &FieldType) -> bool {
        self == from
            || matches!(
                (self, from),
                (FieldType::Uuid, FieldType::String)
                    | (FieldType::String, FieldType::Uuid)
                    // Free JSON is its text: a `jsonb` column is read and written as one.
                    | (FieldType::Json, FieldType::String)
                    | (FieldType::String, FieldType::Json)
            )
    }
}

/// A Kafka topic carrying exactly one message type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Topic {
    pub name: String,
    pub message: String,
    #[serde(default = "default_partitions")]
    pub partitions: i32,
    #[serde(default = "default_replication")]
    pub replication_factor: i16,
    /// Field of `message` used as the Kafka record key (keeps related events ordered).
    #[serde(default)]
    pub key_field: Option<String>,
    /// Services allowed to publish on this topic: the owners of the event. A Publish step in any
    /// other service is an error.
    #[serde(default)]
    pub producers: Vec<String>,
    #[serde(default)]
    pub position: Position,
}

fn default_partitions() -> i32 {
    3
}

fn default_replication() -> i16 {
    1
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Position {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub name: String,
    pub port: u16,
    #[serde(default)]
    pub rpcs: Vec<Rpc>,
    /// Port of the HTTP API (the `routes`). Required as soon as there is a route.
    #[serde(default)]
    pub http_port: Option<u16>,
    #[serde(default)]
    pub routes: Vec<Route>,
    /// The tables of the service's own database.
    #[serde(default)]
    pub tables: Vec<Table>,
    /// Tables removed from the design. The migration drops them, with their rows, from a database that still has them: an
    /// explicit list, like `Table::dropped_columns`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped_tables: Vec<String>,
    /// The search indexes of the service (Meilisearch): what the steps `searchPut`, `searchDelete` and `searchQuery` name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub search_indexes: Vec<SearchIndex>,
    /// The most memory the container of this service may take in the generated stack (`256m`, `1g`), instead of the amount
    /// every service gets (`pods.serviceMemory`): a service that hashes passwords needs more than one that relays events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
    #[serde(default)]
    pub consumers: Vec<Consumer>,
    /// Tasks run on a schedule, with no request and no event: purging what expired, for instance.
    #[serde(default)]
    pub jobs: Vec<Job>,
    #[serde(default)]
    pub position: Position,
    /// What the service is. A `mta` is a ready-made mail service: its consumers are the events it mails (each with a
    /// `mail` rule instead of steps), and its `templates` are the mails. Everything else in it is fixed code.
    #[serde(default, skip_serializing_if = "ServiceKind::is_standard")]
    pub kind: ServiceKind,
    /// The mails of a `mta`: one per event it listens to. Seeded into the database by a migration, and editable there
    /// afterwards (the worker reads them on every cycle).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<MailTemplate>,
    /// The extra addresses a `mta` can send from (a rule picks one with `mail.sender`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub senders: Vec<MailSender>,
    /// The settings of a `realtime` service: the channel its events come on, the path of the stream and how the access
    /// token is read. Required for that kind, refused for the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub realtime: Option<RealtimeConfig>,
    /// A proof-of-work challenge the service hands out (`GET <path>`) for its `verifyChallenge` steps to check, against the
    /// robots that fill in a form: see [`ChallengeConfig`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub challenge: Option<ChallengeConfig>,
    /// Compress the answers of the HTTP API (gzip, brotli or zstd, whichever the client's `Accept-Encoding` prefers): JSON
    /// shrinks to a fraction. Only answers of 256 bytes or more are, never an event stream, a gRPC message or an image (already
    /// compressed). `Vary: Accept-Encoding` tells the caches. A service with no route has nothing to compress.
    #[serde(default, skip_serializing_if = "is_false")]
    pub compression: bool,
    /// Describe the service's tables as a GraphQL schema (`contracts/graphql/<service>.graphql`): one type per table, read
    /// queries by key and as paginated connections, and the relations its foreign keys draw. When the service also has routes
    /// and a `verifyJwt` step, it serves `POST /graphql` (read only): the cookie `access_token` is checked like that step does,
    /// the tenant is the claim `tenantId` (or `tenant_id`), errors carry a machine code in `errors[].extensions.code`
    /// (`NON_AUTHENTIFIE` without a valid cookie), depth and complexity are limited (`GRAPHQL_MAX_DEPTH`,
    /// `GRAPHQL_MAX_COMPLEXITY`) and `GRAPHQL_INTROSPECTION=off` turns introspection off. Each `POST`/`PUT`/`PATCH`/`DELETE` route of the service
    /// is also a mutation (`type Mutation { <routeName>(input: JSON): JSON }`): it plays the route over the loopback with the
    /// caller's cookie, so validation, tenant and `{code, message}` errors are the route's; `input` holds the body fields and
    /// the `{params}` of the path.
    #[serde(default, skip_serializing_if = "is_false")]
    pub graphql: bool,
    /// The sources of a GraphQL gateway: a service with `graphql`, no table, routes and a `verifyJwt` step reads other
    /// services' REST APIs instead of a database, and serves them as one graph on `POST /graphql` (see [`GraphqlSource`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graphql_sources: Vec<GraphqlSource>,
    /// The path the GraphQL endpoint is served on (default `/graphql`): it must start with `/`, with no `{param}` and no
    /// other route of the service on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphql_path: Option<String>,
    /// The claim of the token that names the tenant, for the tables with a tenant column (default: `tenantId`, then
    /// `tenant_id`). Set it when the tokens of the project carry another name (for instance `tid`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphql_tenant_claim: Option<String>,
    /// Headers of the client's request copied to every call of a gateway to the services behind (`X-Frontend-ID`, say), by name,
    /// when the client sent them. The cookie `access_token` always goes along.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graphql_forward_headers: Vec<String>,
    /// The query fields of a gateway that take arguments and answer several blocks at once (see [`GraphqlRoot`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graphql_roots: Vec<GraphqlRoot>,
    /// The roles allowed to call a mutation, by route name (the mutation of a route is named after it). The check runs before
    /// the route is played, and a refusal is `ACCES_REFUSE`; a route that is not listed (or listed empty) is open to any
    /// signed-in caller, the route still doing its own checks.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub graphql_mutation_roles: std::collections::BTreeMap<String, Vec<String>>,
    /// Named sequences of steps, written once and played by an `include` step in any handler of the service.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fragments: Vec<Fragment>,
    /// Publish the public keys of the tokens this service signs on a topic, for the services that check them to keep in
    /// memory (see [`JwksPublish`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jwks_publish: Option<JwksPublish>,
    /// In a `mta` with a rule that has a `mailbox`: the topic told when a mail that had to leave from a user's mailbox fails
    /// for good (see [`MAIL_FAILURE_FIELDS`]). The service must be one of its producers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mail_failure_topic: Option<String>,
}

/// The texts of the event of a `mailFailureTopic`: a new `event_id`, `event_type` (the name of the topic), the key of the
/// `mailbox` and a stable `code` (`AUTH_REFUSEE`, `HOTE_INJOIGNABLE`...). An optional text [`MAIL_FAILURE_EVENT`] also gets
/// the topic of the mail that failed. The address, the content and the password never travel.
pub const MAIL_FAILURE_FIELDS: [&str; 4] = ["event_id", "event_type", "mailbox", "code"];

/// The field of a mail failure with the topic of the event whose mail failed, filled when the message has it.
pub const MAIL_FAILURE_EVENT: &str = "mail_event";

/// The public keys of a service that signs tokens, published as a JWKS on a topic: when the service starts, then every
/// `JWKS_PUBLISH_EVERY_SECS` (300 by default), so that a topic that forgets its old records still holds them. The record is
/// the topic's event, keyed by the name of the service: a `keys` list whose items have the texts `kty`, `crv`, `alg`, `kid`
/// and `x` (the shape of the API schema `Jwks`). A service whose `verifyJwt` has the source `topic` reads the topic from
/// its start, on its own (no consumer group: every instance reads everything), and keeps the last keys of each publisher:
/// it checks a token without calling anyone, and a rotation reaches it as soon as the publisher restarts with its new
/// seeds. Nothing private is ever published.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct JwksPublish {
    /// The topic the keys go to. This service must be one of its producers.
    pub topic: String,
    /// The seeds whose public keys are published, the first being the one that signs (like the step `jwks`).
    pub key_envs: Vec<String>,
}

/// The fields of an item of the `keys` list of a JWKS: the event of a topic that carries one has them, as texts.
pub const JWK_FIELDS: [&str; 5] = ["kty", "crv", "alg", "kid", "x"];

/// A type of a gateway's graph, read from a REST API of another service. `GET <path>` answers the rows (a JSON array, or an
/// object whose `items` is one); `GET <path>/<key>` answers one. The cookie `access_token` of the caller is sent along, so the
/// service behind applies its own checks and its own tenant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphqlSource {
    /// The GraphQL type (PascalCase), unique in the service.
    pub name: String,
    /// The environment variable holding the base URL of the service behind (never a value of a query).
    pub base_url_env: String,
    /// The path of the collection, starting with `/` (`/articles`).
    pub path: String,
    /// The fields of a row (the JSON properties of the answer): the others are not exposed.
    #[serde(default)]
    pub fields: Vec<GraphqlSourceField>,
    /// The field that identifies a row: it adds the query `<type>(<key>: ID!)`, read at `GET <path>/<key>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Fields that read other sources, a nested query being one call per relation however many rows it has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<GraphqlRelation>,
    /// Fields computed from the row (or from the rows of a relation), declared rather than coded.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub computed: Vec<GraphqlComputed>,
    /// The roles allowed to read this type (claims `roles` / `role` of the JWT); empty: any signed-in caller.
    /// A caller without one of them gets the field `null` and an `ACCES_REFUSE` error at its path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
}

/// A field computed from integers of a row. A missing operand makes the field `null`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphqlComputed {
    /// Name of the field (camelCase), not used by a field or a relation of the source.
    pub name: String,
    #[serde(flatten)]
    pub kind: GraphqlComputedKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GraphqlComputedKind {
    /// The product of integer fields of the row (`Long`).
    Product { fields: Vec<String> },
    /// `numerator / denominator`, two integer fields of the row (`Float`, `null` when the denominator is 0).
    Ratio {
        numerator: String,
        denominator: String,
    },
    /// The sum, over the rows of a `many` relation of the source, of an integer field of the related rows, or of its product
    /// with `times` (`Long`): `valeurStock = sum(quantite * prixCentimes)`.
    Sum {
        relation: String,
        field: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        times: Option<String>,
    },
    /// The whole days from today (UTC) to the date held by `field` (a `string` or `timestamp` starting with `YYYY-MM-DD`):
    /// negative once past, `null` when the field is absent or not a date (`Long`): `joursRestants` of a `dlc`.
    DaysUntil { field: String },
}

/// A query field of a gateway: `<name>(<args>): <Name>!`, an object whose blocks each read a source. A block that fails is
/// `null` with its own error (the code and message of the service behind), the others are answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphqlRoot {
    /// The query field (camelCase), unique among the roots and the queries of the sources.
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<GraphqlArg>,
    /// Read before anything else: a refusal or a `404` of this route stops the whole request, with the code of the answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<GraphqlGuard>,
    #[serde(default)]
    pub blocks: Vec<GraphqlBlock>,
    /// Totals over the rows of a `many` block of the root (`Long`): the root type gets one field per entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sums: Vec<GraphqlRootSum>,
}

/// `<name> = sum(field [* times])` over the rows of the block `block` of a root. Operands are numeric fields of the block's
/// source; a `double` operand makes the term rounded to the nearest integer (a row without the operand counts for nothing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphqlRootSum {
    /// Name of the field (camelCase), not used by a block of the root.
    pub name: String,
    /// The `field` of a block of the root, which must be `many`.
    pub block: String,
    /// Left out (or empty): the total counts the rows of the block, without `times`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub times: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphqlArg {
    /// camelCase.
    pub name: String,
    #[serde(rename = "type")]
    pub ty: ColumnType,
    /// Without a default, the argument is `Type!`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Without a default, the argument is nullable (`Type`): when the caller leaves it out, the query parameters it feeds
    /// are not sent. Not for an argument used in a `guard` or block `path` (`{arg}`), which must have a value.
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
}

/// `GET <path>` on the service of `source`, `{arg}` standing for the value of an argument of the root.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphqlGuard {
    /// The `name` of the source whose base URL is used.
    pub source: String,
    pub path: String,
}

/// A field of a root that reads `source` (`GET <path>?<param>=<value>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphqlBlock {
    /// Name of the field (camelCase).
    pub field: String,
    pub source: String,
    /// A list of rows (`[Source!]`) rather than the first one (`Source`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub many: bool,
    /// Query parameters of the call: parameter name -> argument of the root that gives its value.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub params: std::collections::BTreeMap<String, String>,
    /// Query parameters with a constant value (`archive` -> `tous`); an argument of `params` wins on the same name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub fixed_params: std::collections::BTreeMap<String, String>,
    /// Path of the call instead of the source's own, `{arg}` standing for an argument of the root (`/entrepots/{id}/capacite`).
    /// The answer is then one object (`Source`, with `many` false) rather than a list of rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphqlSourceField {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: ColumnType,
    #[serde(default, skip_serializing_if = "is_false")]
    pub nullable: bool,
    /// For a `string` field: upstream value -> name of the GraphQL enumeration value (`entree` -> `ENTREE`). The field then
    /// has the enumeration type `<Source><Field>`; a value the map lacks is an error of the field.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub values: std::collections::BTreeMap<String, String>,
}

/// A field of a source that reads another source: the rows of `target` whose `target_field` equals the `via` field of the row.
/// The lookups of all the rows of a response are grouped (a dataloader): one call `GET <target path>?<target_field>=<value>`
/// per row, or, with `batch_param`, a single `GET <target path>?<batch_param>=<v1>,<v2>,...` for the whole batch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GraphqlRelation {
    /// Name of the field (camelCase).
    pub field: String,
    /// The `name` of the source it reads.
    pub target: String,
    /// Field of this source holding the value to look for.
    pub via: String,
    /// Field of the target that must equal it.
    pub target_field: String,
    /// A list of rows (`[Target!]!`) rather than at most one (`Target`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub many: bool,
    /// Query parameter of the target taking a comma-separated list of values: one call for the whole batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_param: Option<String>,
    /// Query parameters with a constant value added to every call of the relation (`archive` -> `tous`). The filter on
    /// `targetField` (or `batchParam`) wins on the same name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub fixed_params: std::collections::BTreeMap<String, String>,
}

/// A named sequence of steps shared by the handlers of a service, or of every service when it is a fragment of the
/// project (verify the token, require a tenant, build the event envelope...). An `include` step stands for exactly
/// these steps, in place: what they bind is visible after it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fragment {
    /// Lower case letters, digits and `_`, starting with a letter; unique among the fragments of the service and
    /// those of the project.
    pub name: String,
    #[serde(default)]
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ServiceKind {
    /// Built from the rpcs, routes, consumers and jobs the author draws.
    #[default]
    Standard,
    /// A ready-made mail transfer agent: queue, worker, DKIM, SMTP delivery, bounces, health and metrics.
    Mta,
    /// A ready-made service that pushes events to browsers over SSE (server-sent events): the API publishes an event on a
    /// channel of DragonflyDB (or Valkey, or Redis) and this service hands it to the browsers it is for. Built to hold
    /// tens of thousands of open streams on one instance in a bounded amount of memory.
    Realtime,
}

impl ServiceKind {
    pub fn is_standard(&self) -> bool {
        *self == ServiceKind::Standard
    }
}

/// What the project decides about a `realtime` service. The rest of it (the index of the streams, the limits, the sessions,
/// the health and the metrics) is fixed code, set by the environment of the deployment.
///
/// The access token is a JWT signed with EdDSA, whose public key is read from the `JWKS_URL` of the environment. Its claims
/// are `sub` (the account), `sid` (the session), `exp`, and optionally `tid` (the company) and `permissions` (the rights of
/// the account, `module.view` or `module.manage`). A system with no companies leaves `tid` out; one with no permissions
/// leaves `permissions` out and addresses accounts.
///
/// The events are published by the API on the channel as JSON: `{"type": "contact.updated", "tenantId": "…",
/// "permission": "contacts.view", "data": {"id": "…"}}`. An event is for the streams that have a permission (`permission`),
/// for named accounts (`accountIds`), or for every stream of an account (`accountId`). `tenantId` narrows the first two to
/// one company; without it they are for the streams that have no company, and a scope never leaks into the other. The
/// service does not know what a type means.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RealtimeConfig {
    /// The pub/sub channel the events are published on.
    #[serde(default = "default_realtime_channel")]
    pub channel: String,
    /// The path the browsers open the stream on (`GET`).
    #[serde(default = "default_realtime_path")]
    pub path: String,
    /// The cookie that holds the access token.
    #[serde(default = "default_realtime_cookie")]
    pub access_cookie: String,
    /// The issuer (`iss`) the access tokens must have.
    #[serde(default = "default_realtime_issuer")]
    pub issuer: String,
    /// The prefix of the keys where the API leaves the trace of each session: `<prefix>:<session id>` holds
    /// `{"accountId", "tenantId", "exp"}` and expires with the access token it was written for. A stream lives while its
    /// session does.
    #[serde(default = "default_realtime_session_prefix")]
    pub session_key_prefix: String,
}

fn default_realtime_channel() -> String {
    "live-events".into()
}
fn default_realtime_path() -> String {
    "/v1/events".into()
}
fn default_realtime_cookie() -> String {
    "access_token".into()
}
fn default_realtime_issuer() -> String {
    "api".into()
}
fn default_realtime_session_prefix() -> String {
    "sess".into()
}

impl Default for RealtimeConfig {
    fn default() -> Self {
        Self {
            channel: default_realtime_channel(),
            path: default_realtime_path(),
            access_cookie: default_realtime_cookie(),
            issuer: default_realtime_issuer(),
            session_key_prefix: default_realtime_session_prefix(),
        }
    }
}

/// One mail of a `mta`, rendered with [Tera](https://keats.github.io/tera/) from the fields of the event (their names
/// as declared in the schema): `{{ name }}`. The HTML is escaped, the subject and the text are not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MailTemplate {
    /// The topic it is the mail of.
    pub event_type: String,
    pub subject: String,
    /// The HTML written by hand. Ignored when the mail has a `design`.
    #[serde(default)]
    pub html: String,
    /// The plain text written by hand. Ignored when the mail has a `design`.
    #[serde(default)]
    pub text: String,
    /// The mail composed as blocks: its HTML and its text are derived from it (see [`MailTemplate::bodies`]). Absent for a
    /// mail written by hand, which keeps working as it always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<crate::maildesign::MailDesign>,
}

impl MailTemplate {
    /// The HTML and the plain text the mail is sent with: derived from the design when there is one, as written otherwise.
    pub fn bodies(&self) -> (String, String) {
        match &self.design {
            Some(d) => (
                crate::maildesign::render_html(d),
                crate::maildesign::render_text(d),
            ),
            None => (self.html.clone(), self.text.clone()),
        }
    }
}

/// What a `mta` does with an event it listens to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MailRule {
    /// The text field of the event that holds the recipient's address.
    pub recipient: String,
    /// An event without an address is skipped instead of being an error.
    #[serde(default)]
    pub optional_recipient: bool,
    /// The text field that identifies the event: the same value is mailed once, whatever Kafka redelivers.
    pub dedup_field: String,
    /// What identifies it when that field is empty.
    #[serde(default)]
    pub dedup_fallback: DedupFallback,
    /// A text field with a company name: the sender shows as `<company> via <SMTP_FROM_NAME>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_company_via: Option<String>,
    /// A text field with the address replies go to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// The `id` of one of the service's `senders`: the mail leaves from that address and is signed with its key. Without
    /// it, the service's own address (`SMTP_FROM_EMAIL`) is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    /// A text field with the key of a user's mailbox (defined at run time by `PUT /mailboxes/{key}`): the mail leaves
    /// from that mailbox, through its own SMTP server. A key with no mailbox fails the mail, unless `mailboxOptional`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mailbox: Option<String>,
    /// Without a mailbox for the event, the mail leaves from `sender` (or the service's address) instead of failing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mailbox_optional: bool,
    /// The tags of the mail, for the mail platforms that sort and measure by tag (`MAIL_TAGS_FORMAT`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<MailTag>,
}

/// A tag of a mail: a name with either a fixed `value` or the `field` of the event it is read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MailTag {
    /// `[A-Za-z0-9_-]`, 64 characters at most.
    pub name: String,
    /// `[A-Za-z0-9_-]`, 128 characters at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// A text field of the event; other characters than those of `value` become `_`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

/// An address a `mta` can send from besides its own, with its own DKIM identity. The private key is not in the project:
/// it is read from `SENDER_<ID>_DKIM_PRIVATE_KEY_PATH` (or `..._PEM`) when the service starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MailSender {
    /// Name a rule refers to (`[a-z][a-z0-9_]*`).
    pub id: String,
    /// The `From` address, e.g. `achats@mon-entreprise.fr`.
    pub email: String,
    /// The display name (the service's `SMTP_FROM_NAME` when empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// DKIM selector published in the DNS of `dkimDomain`.
    pub dkim_selector: String,
    /// DKIM signing domain: the domain of `email`, for the mail to be aligned (DMARC).
    pub dkim_domain: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum DedupFallback {
    /// One mail per address.
    Recipient,
    /// One mail per topic and address.
    #[default]
    TopicAndRecipient,
    /// The event is refused: no mail without an identity.
    Reject,
}

/// A task a service runs every `every_secs` seconds, from its start-up and in the transaction of its steps. It has
/// no `input`, and no response to give. Every instance of the service runs it: its steps should be safe to repeat
/// (a `DELETE` of what expired is).
/// A search index of Meilisearch (`MEILI_URL`): documents of one API schema, found by the words they hold. The database
/// stays the truth: the index is a copy the flows keep up to date (`searchPut` after a write, `searchDelete` after a removal),
/// through a queue written in the transaction of the handler, so that nothing committed is ever missing from it for long.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchIndex {
    /// The name of the index: lowercase letters, digits, `_` and `-` (`products`).
    pub name: String,
    /// The API schema of a document.
    pub schema: String,
    /// The field of the schema that identifies a document (its primary key): a text, a uuid or a whole number.
    pub key: String,
    /// The fields the words are looked for in, most important first. Empty: every field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub searchable: Vec<String>,
    /// The fields a `searchQuery` can filter on (`filters`): the tenant, a status.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filterable: Vec<String>,
    /// The fields a `searchQuery` can sort by (`sort`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sortable: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub name: String,
    pub every_secs: u32,
    #[serde(default)]
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Rpc {
    pub name: String,
    pub request: String,
    pub response: String,
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// A column type. `Timestamp` and `Uuid` are stored natively but read and written as text
/// (RFC 3339, canonical UUID) by the flows, so that they are plain strings everywhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ColumnType {
    String,
    Bool,
    Int32,
    Int64,
    Float,
    Double,
    Timestamp,
    Uuid,
    Jsonb,
}

impl ColumnType {
    pub const ALL: [ColumnType; 9] = [
        ColumnType::String,
        ColumnType::Bool,
        ColumnType::Int32,
        ColumnType::Int64,
        ColumnType::Float,
        ColumnType::Double,
        ColumnType::Timestamp,
        ColumnType::Uuid,
        ColumnType::Jsonb,
    ];

    /// The PostgreSQL type.
    pub fn sql(self) -> &'static str {
        match self {
            ColumnType::String => "TEXT",
            ColumnType::Bool => "BOOLEAN",
            ColumnType::Int32 => "INTEGER",
            ColumnType::Int64 => "BIGINT",
            ColumnType::Float => "REAL",
            ColumnType::Double => "DOUBLE PRECISION",
            ColumnType::Timestamp => "TIMESTAMPTZ",
            ColumnType::Uuid => "UUID",
            ColumnType::Jsonb => "JSONB",
        }
    }

    fn is_numeric(self) -> bool {
        matches!(
            self,
            ColumnType::Int32 | ColumnType::Int64 | ColumnType::Float | ColumnType::Double
        )
    }

    /// Whether a column of this type can be converted to `to` by `USING col::to`, with the meaning kept: numbers among
    /// themselves, `bool` and `int32`, anything to text, and text to anything (which fails, with nothing changed, on a
    /// value that is not of the target type). Other pairs (a uuid to a number, a timestamp to a bool) have no sound cast.
    pub fn converts_to(self, to: ColumnType) -> bool {
        self != to
            && (self.is_numeric() && to.is_numeric()
                || to == ColumnType::String
                || self == ColumnType::String
                || matches!(
                    (self, to),
                    (ColumnType::Bool, ColumnType::Int32) | (ColumnType::Int32, ColumnType::Bool)
                ))
    }

    /// Whether the conversion to `to` can fail or lose precision on existing values.
    pub fn conversion_is_lossy(self, to: ColumnType) -> bool {
        self == ColumnType::String && to != ColumnType::String
            || matches!(
                (self, to),
                (ColumnType::Int64, ColumnType::Int32)
                    | (ColumnType::Double, ColumnType::Float)
                    | (
                        ColumnType::Float | ColumnType::Double,
                        ColumnType::Int32 | ColumnType::Int64
                    )
                    | (ColumnType::Int64, ColumnType::Float)
                    | (ColumnType::Int32 | ColumnType::Int64, ColumnType::Bool)
            )
    }

    /// The type a flow sees.
    pub fn field_type(self) -> FieldType {
        match self {
            ColumnType::String | ColumnType::Timestamp | ColumnType::Jsonb => FieldType::String,
            ColumnType::Uuid => FieldType::Uuid,
            ColumnType::Bool => FieldType::Bool,
            ColumnType::Int32 => FieldType::Int32,
            ColumnType::Int64 => FieldType::Int64,
            ColumnType::Float => FieldType::Float,
            ColumnType::Double => FieldType::Double,
        }
    }

    /// Whether the database type differs from the text a flow reads and writes (it needs a cast).
    /// A `jsonb` column is the JSON document as text.
    pub fn is_text_cast(self) -> bool {
        matches!(
            self,
            ColumnType::Timestamp | ColumnType::Uuid | ColumnType::Jsonb
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Column {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: ColumnType,
    #[serde(default)]
    pub nullable: bool,
    #[serde(default)]
    pub primary_key: bool,
    /// SQL expression used when an insert does not give the column a value (`now()`, `0`, `'new'`).
    #[serde(default)]
    pub default: Option<String>,
    /// The names this column had before, oldest first. The snapshot of the schema has no history, so a rename is
    /// recorded here: the migration renames the column of a database that still has an old name (and only then), which
    /// keeps its data. A name stays listed for as long as a database may still carry it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renamed_from: Vec<String>,
    /// The type before a change of type. The migration converts the column (`USING col::type`) when the database does not
    /// have the current type yet; the conversion must be a sound one (`E_RETYPE_UNSUPPORTED`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retyped_from: Option<ColumnType>,
    /// Whether the column was nullable before a change of nullability. Making a column required fills its nulls with the
    /// default first (and fails when there is none and a row holds a null: nothing is lost, the start-up stops).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nullable_from: Option<bool>,
}

impl Column {
    pub fn new(name: impl Into<String>, ty: ColumnType) -> Self {
        Self {
            name: name.into(),
            ty,
            nullable: false,
            primary_key: false,
            default: None,
            renamed_from: vec![],
            retyped_from: None,
            nullable_from: None,
        }
    }

    /// An insert must give a value to the columns that cannot be left out.
    pub fn is_required_on_insert(&self) -> bool {
        !self.nullable && self.default.as_deref().is_none_or(|d| d.trim().is_empty())
    }
}

/// A table of the database of a service. Identifiers are snake_case, so they can be quoted safely.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    pub name: String,
    #[serde(default)]
    pub columns: Vec<Column>,
    /// `UNIQUE (a, b)`: the columns together identify at most one row.
    #[serde(default)]
    pub uniques: Vec<UniqueConstraint>,
    #[serde(default)]
    pub indexes: Vec<Index>,
    /// Foreign keys, composite when they name several columns.
    #[serde(default)]
    pub foreign_keys: Vec<ForeignKey>,
    /// The column that says which tenant a row belongs to. Every SQL step on the table is filtered by it and every insert
    /// sets it, from the variable of the same name that the handler has bound (for example from a verified token): an
    /// author cannot forget it, and cannot read or write another tenant's rows with these steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_column: Option<String>,
    /// Rows are never removed: a `delete` sets `deleted_at` instead, and `select`, `update` and `delete` skip the rows that
    /// have it. The table needs a nullable timestamp column `deleted_at`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub soft_delete: bool,
    /// The names this table had before, oldest first (see `Column::renamed_from`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renamed_from: Vec<String>,
    /// Columns removed from the design. The migration drops them from a database that still has them, with their data:
    /// this is destructive, so it is an explicit list and not the mere absence of the column.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped_columns: Vec<String>,
    /// Indexes and unique constraints removed from the design, by name. The migration drops them from a database that still
    /// has them: left there, a unique index would go on refusing what the design now allows. An explicit list, like
    /// `dropped_columns`. (An index that keeps its name but changes its columns or its uniqueness is rebuilt by itself.)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped_indexes: Vec<String>,
    /// The roles allowed to read this table through the GraphQL endpoint (the token's claim `roles`, a list, or `role`, a
    /// string). Empty: any signed-in caller. The check runs before any row is read, for a root query as well as for a
    /// relation that reaches the table, and a refusal is `ACCES_REFUSE`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graphql_roles: Vec<String>,
}

/// The column a soft delete sets.
pub const DELETED_AT: &str = "deleted_at";

impl Table {
    pub fn new(name: impl Into<String>, columns: Vec<Column>) -> Self {
        Self {
            name: name.into(),
            columns,
            uniques: vec![],
            indexes: vec![],
            foreign_keys: vec![],
            tenant_column: None,
            soft_delete: false,
            renamed_from: vec![],
            dropped_columns: vec![],
            dropped_indexes: vec![],
            graphql_roles: vec![],
        }
    }

    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name == name)
    }

    /// The name PostgreSQL gives to the primary key of the table.
    pub fn primary_key_name(&self) -> String {
        format!("{}_pkey", self.name)
    }

    /// The primary key, in the order of the columns.
    pub fn primary_key(&self) -> Vec<&str> {
        self.columns
            .iter()
            .filter(|c| c.primary_key)
            .map(|c| c.name.as_str())
            .collect()
    }

    /// Whether `columns` (in any order) are guaranteed unique: the primary key, a `UNIQUE`
    /// constraint or a unique index made of exactly these columns. A foreign key may only
    /// reference such a set.
    pub fn is_unique_key(&self, columns: &[String]) -> bool {
        let same = |other: &[&str]| {
            other.len() == columns.len() && columns.iter().all(|c| other.contains(&c.as_str()))
        };
        same(&self.primary_key())
            || self
                .uniques
                .iter()
                .map(|u| &u.columns)
                .chain(self.indexes.iter().filter(|i| i.unique).map(|i| &i.columns))
                .any(|cols| same(&cols.iter().map(String::as_str).collect::<Vec<_>>()))
    }
}

/// A named `UNIQUE` constraint. Postgres backs it with an index of the same name, so the name
/// is shared with the indexes of the service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UniqueConstraint {
    pub name: String,
    pub columns: Vec<String>,
}

/// A secondary index, optionally unique, on one or several columns (the order matters).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub name: String,
    pub columns: Vec<String>,
    #[serde(default)]
    pub unique: bool,
}

/// `FOREIGN KEY (columns) REFERENCES ref_table (ref_columns)`, within the database of the
/// service. `columns[i]` points at `ref_columns[i]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ForeignKey {
    pub name: String,
    pub columns: Vec<String>,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
    #[serde(default)]
    pub on_delete: ReferentialAction,
    #[serde(default)]
    pub on_update: ReferentialAction,
}

/// What happens to the rows holding a foreign key when the row they point at is deleted or updated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ReferentialAction {
    #[default]
    NoAction,
    Restrict,
    Cascade,
    SetNull,
    SetDefault,
}

impl ReferentialAction {
    pub const ALL: [ReferentialAction; 5] = [
        ReferentialAction::NoAction,
        ReferentialAction::Restrict,
        ReferentialAction::Cascade,
        ReferentialAction::SetNull,
        ReferentialAction::SetDefault,
    ];

    pub fn sql(self) -> &'static str {
        match self {
            ReferentialAction::NoAction => "NO ACTION",
            ReferentialAction::Restrict => "RESTRICT",
            ReferentialAction::Cascade => "CASCADE",
            ReferentialAction::SetNull => "SET NULL",
            ReferentialAction::SetDefault => "SET DEFAULT",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl HttpMethod {
    pub const ALL: [HttpMethod; 5] = [
        HttpMethod::Get,
        HttpMethod::Post,
        HttpMethod::Put,
        HttpMethod::Patch,
        HttpMethod::Delete,
    ];

    /// Upper case, as written in a request line.
    pub fn as_str(self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Put => "PUT",
            HttpMethod::Patch => "PATCH",
            HttpMethod::Delete => "DELETE",
        }
    }

    /// Whether the request schema travels in a JSON body (otherwise in the query string).
    pub fn has_body(self) -> bool {
        matches!(self, HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch)
    }
}

/// An HTTP endpoint of a service, for the front. `path` can hold `{params}` that fill the
/// fields of the `request` schema with the same name; the other fields come from the JSON body
/// (POST, PUT, PATCH) or from the query string (GET, DELETE). Both schemas are API schemas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    /// Name of the handler (snake_case): the function generated in `flows::api`.
    pub name: String,
    pub method: HttpMethod,
    pub path: String,
    pub request: String,
    pub response: String,
    /// Success status code (200, 201, 202 or 204: no content, the response is not sent).
    #[serde(default = "default_status")]
    pub status: u16,
    /// How the response is written: JSON (default), or CSV for a route whose response schema is one list of
    /// messages (`text/csv`, one column per scalar field of the item, RFC 4180).
    #[serde(default, skip_serializing_if = "is_default_format")]
    pub response_format: BodyFormat,
    /// How the body is read: JSON (default), or CSV for a `POST`/`PUT`/`PATCH` whose request schema is one list
    /// of messages (`text/csv`, first line = header, one item per following line).
    #[serde(default, skip_serializing_if = "is_default_format")]
    pub body_format: BodyFormat,
    /// What a CSV body does with a line that is refused when it is read (wrong cell count, a cell that is not of its
    /// column's type): `allOrNothing` (default) refuses the whole file with a 400; `partial` keeps the valid lines and
    /// fills the `rejected` list of the response (`{ line, column, message }`) with the others.
    #[serde(default, skip_serializing_if = "is_default_csv_mode")]
    pub csv_mode: CsvMode,
    /// The route is for the other services of the stack, never for the outside (a JWKS, a lookup another service makes):
    /// the proxy does not send it anything, it is left out of the OpenAPI document and of the GraphQL mutations, and the
    /// service itself answers `404` to a request that came through a proxy (one that carries `Forwarded`,
    /// `X-Forwarded-For` or `X-Forwarded-Host`, which a proxy adds and a caller from outside cannot take off).
    #[serde(default, skip_serializing_if = "is_false")]
    pub internal: bool,
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// How a CSV body treats the lines that are refused when it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum CsvMode {
    #[default]
    AllOrNothing,
    Partial,
}

fn is_default_csv_mode(m: &CsvMode) -> bool {
    *m == CsvMode::AllOrNothing
}

/// The format of an HTTP body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum BodyFormat {
    #[default]
    Json,
    Csv,
}

fn is_default_format(f: &BodyFormat) -> bool {
    *f == BodyFormat::Json
}

/// Largest CSV body a route reads, in bytes.
pub const CSV_MAX_BODY_BYTES: usize = 5 * 1024 * 1024;

/// The list that a CSV body or answer is made of: the one repeated message field of `message` that is not filled
/// by the path (`params`) or a header, and the item it holds. A CSV line is flat, so the item has only single
/// scalar fields.
pub fn csv_list<'a>(
    project: &'a Project,
    message: &'a Message,
    params: &[String],
) -> Result<(&'a Field, &'a Message), String> {
    let lists: Vec<&Field> = message
        .fields
        .iter()
        .filter(|f| f.repeated && f.source.is_none() && !params.contains(&f.name))
        .collect();
    let [list] = lists[..] else {
        return Err("it needs exactly one list field (the lines of the file)".into());
    };
    let FieldType::Message { name } = &list.ty else {
        return Err(format!(
            "the list `{}` must hold a schema (one per line), not single values",
            list.name
        ));
    };
    let Some(item) = project.message(name) else {
        return Err(format!("the list `{}` holds an unknown schema", list.name));
    };
    if let Some(f) = item.fields.iter().find(|f| f.repeated || f.ty.is_message()) {
        return Err(format!(
            "`{}` has a list or a nested schema (`{}`): a line of CSV is flat",
            item.name, f.name
        ));
    }
    if item.fields.is_empty() {
        return Err(format!(
            "`{}` has no field: nothing to write on a line",
            item.name
        ));
    }
    Ok((list, item))
}

/// Clock tolerance of a signed webhook: Stripe's own default.
fn default_tolerance_secs() -> u32 {
    300
}

fn default_status() -> u16 {
    200
}

/// First port tried for the HTTP API of a service.
pub const DEFAULT_HTTP_PORT: u16 = 8080;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Consumer {
    pub name: String,
    pub topic: String,
    /// Kafka consumer group. Defaults to `<service>-<consumer>`.
    #[serde(default)]
    pub group_id: Option<String>,
    /// Kafka delivers at least once: the same event can arrive twice. With this field of the event, which
    /// identifies it, an event already handled is skipped: the check and the effects of the first handling
    /// are in the same transaction.
    #[serde(default)]
    pub idempotent_on: Option<String>,
    /// How an event whose handling fails is tried again before it goes to `<topic>.dlq`. Left out: about five minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<ConsumerRetry>,
    /// In a `mta`: the mail this event sends, instead of steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mail: Option<MailRule>,
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// How a consumer tries an event again. While the database or the network is away the event waits however long it takes, and
/// an event that is refused (a 4xx, a constraint, bytes that cannot be read) leaves after three quick attempts at most: the
/// attempts counted here are those of the other errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ConsumerRetry {
    /// Attempts before the event goes to the dead-letter topic, the first one included.
    pub attempts: u32,
    /// Wait after the first failure, in milliseconds; it doubles on each following one, give or take a fifth.
    pub backoff_ms: u64,
    /// The longest wait between two attempts, in milliseconds.
    pub max_backoff_ms: u64,
}

pub const MAX_CONSUMER_ATTEMPTS: u32 = 1000;
pub const MAX_CONSUMER_BACKOFF_MS: u64 = 3_600_000;

/// The same as `Retry::default()` of the runtime.
impl Default for ConsumerRetry {
    fn default() -> Self {
        Self {
            attempts: 12,
            backoff_ms: 500,
            max_backoff_ms: 60_000,
        }
    }
}

impl Service {
    /// Whether a consumer skips the events it already handled, which needs the `processed_events` table.
    pub fn has_idempotent_consumers(&self) -> bool {
        self.consumers.iter().any(|c| c.idempotent_on.is_some())
    }
}

/// One block of a handler, the equivalent of an Elementor widget.
// (The SQL step holds much more than the others. Steps live in lists that are walked, not copied in bulk: boxing it
// would only add an indirection to every match.)
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Step {
    /// Emit a structured log line. `{input.field}` placeholders are replaced by values.
    #[serde(rename_all = "camelCase")]
    Log {
        id: String,
        level: LogLevel,
        message: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Bind a scalar variable.
    #[serde(rename_all = "camelCase")]
    Let {
        id: String,
        name: String,
        #[serde(rename = "valueType")]
        value_type: FieldType,
        /// `Option<T>`: the value may be absent (`null` as a literal).
        #[serde(default)]
        optional: bool,
        /// `Vec<T>`: a list (a JSON array as a literal).
        #[serde(default)]
        repeated: bool,
        /// A later `assign` step (in this list, a branch or a loop) may give it another value.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        mutable: bool,
        value: Expr,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Give a new value to a variable declared with `mutable` on its `let` step, wherever the step sits
    /// below it (a branch, a loop).
    #[serde(rename_all = "camelCase")]
    Assign {
        id: String,
        name: String,
        value: Expr,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Add an element at the end of a list declared by a `let` step with `repeated` and `mutable`, wherever the step sits
    /// below it: in a `forEach`, this builds a list out of another one.
    #[serde(rename_all = "camelCase")]
    Append {
        id: String,
        /// The list variable.
        list: String,
        /// The element: a value of the type of the list (an `object` for a list of a schema).
        value: Expr,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Publish an event on a topic.
    #[serde(rename_all = "camelCase")]
    Publish {
        id: String,
        topic: String,
        #[serde(default)]
        payload: Vec<Assignment>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Pushes an event to the browsers through a real-time service: a JSON message on its channel, handed to the open
    /// streams it is for. Sent once the flow has committed (never for a run that fails), best effort: the database is
    /// the truth and the browser reads its state again, so a lost event never fails the request.
    ///
    /// The audience is explicit, as the real-time service requires: `accountId` (every stream of that account), or
    /// `permission` (`module.view` or `module.manage`) and/or `accountIds`, narrowed to one company by `tenantId`
    /// (without it, the streams that have no company). `data` holds a few identifiers, never content.
    #[serde(rename_all = "camelCase")]
    PublishLive {
        id: String,
        /// The real-time service whose channel the event goes to.
        service: String,
        /// `domain.action`, written as is on the `event:` line of the stream.
        event: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_id: Option<Expr>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tenant_id: Option<Expr>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permission: Option<String>,
        /// A list of account ids (`Vec<String>`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_ids: Option<Expr>,
        /// The tab that made the change (the `X-Client-Id` header): it does not get the event back.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<Expr>,
        /// Up to 4 entries: the field is the key, the value a text of 64 characters at most.
        #[serde(default)]
        data: Vec<Assignment>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Tells a real-time service that the rights of an account changed (its `grants.updated` control message). With
    /// `permissions` (a list of `module.view|manage`), the open streams of that account in that company adopt them and
    /// the browser reads its state again; without, those streams close (the account left the company). Sent once the
    /// flow has committed, best effort, like `publishLive`.
    #[serde(rename_all = "camelCase")]
    LiveGrants {
        id: String,
        /// The real-time service whose channel the message goes to.
        service: String,
        account_id: Expr,
        /// The company; without it, the streams that have none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tenant_id: Option<Expr>,
        /// A list of `module.view|manage` (`Vec<String>`); absent: the streams close.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permissions: Option<Expr>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Leaves the trace of a session where a real-time service reads it: `<sessionKeyPrefix>:<sessionId>` =
    /// `{accountId, tenantId, exp}`, with a lifetime of `ttlSeconds` (the one of the access token it goes with). A stream
    /// of the real-time service lives while that trace does; when the session changed company, its streams in the old one
    /// close at once and the browser opens another with its new token. The prefix is the one of the service's settings, so both
    /// sides cannot drift. Written once the flow has committed, best effort, like `publishLive`.
    #[serde(rename_all = "camelCase")]
    SessionTrace {
        id: String,
        /// The real-time service that reads the trace.
        service: String,
        session_id: Expr,
        account_id: Expr,
        /// The company; absent in a system without companies.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tenant_id: Option<Expr>,
        /// Lifetime of the trace, in seconds (an integer, the one of the access token).
        ttl_seconds: Expr,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Revokes the trace of a session (logout, refresh token revoked): its streams close at once instead of at their next
    /// deadline, and it cannot open another with an access token that has not expired yet. Written once the flow has committed, best effort.
    #[serde(rename_all = "camelCase")]
    SessionRevoke {
        id: String,
        /// The real-time service that reads the trace.
        service: String,
        session_id: Expr,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Call an RPC of another service.
    #[serde(rename_all = "camelCase")]
    CallRpc {
        id: String,
        service: String,
        method: String,
        #[serde(default)]
        request: Vec<Assignment>,
        /// Variable receiving the response message.
        #[serde(default)]
        bind: Option<String>,
        /// Cut the calls to this service while it fails: see [`CircuitConfig`]. Shared by every step that calls it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        circuit: Option<CircuitConfig>,
        /// At most this many calls of this step at the same time (a bulkhead): the next one is refused at once with a 503, not
        /// queued behind a slow service.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_concurrent: Option<u32>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Branch {
        id: String,
        condition: Condition,
        #[serde(default)]
        then: Vec<Step>,
        #[serde(default)]
        otherwise: Vec<Step>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Return the RPC or route response. An HTTP route can also pick its success `status` and set `cookies`.
    #[serde(rename_all = "camelCase")]
    Respond {
        id: String,
        #[serde(default)]
        fields: Vec<Assignment>,
        /// Routes: the success status (200, 201 or 202), instead of the route's own.
        #[serde(default)]
        status: Option<u16>,
        /// Routes: `Set-Cookie` headers.
        #[serde(default)]
        cookies: Vec<Cookie>,
        /// Routes: free response headers (`Cache-Control`, `Location`, `X-Total-Count`...), their value read from the flow.
        #[serde(default)]
        headers: Vec<ResponseHeader>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Counts this attempt under `key` and, past `max` attempts in the last `window_secs`, ends the route
    /// with a 429 and a `Retry-After`. A sliding window per key, kept in the memory of the process, or, with
    /// `shared`, in the key-value server of the project, so that the limit is the same whatever the number of replicas.
    #[serde(rename_all = "camelCase")]
    RateLimit {
        id: String,
        key: Expr,
        max: u32,
        window_secs: u32,
        /// Count in DragonflyDB (or Valkey, Redis: `DRAGONFLY_URL`) instead of in the memory of each instance. When the server
        /// cannot be reached the step counts in memory, as it would without this option: it never refuses a request for that.
        #[serde(default)]
        shared: bool,
        /// The machine code of the 429 (`TROP_DE_TENTATIVES`), so that a client tells this refusal from any other. None by default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        /// What the 429 says, instead of `too many attempts, try again later`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Checks the solution of a proof-of-work challenge (see [`ChallengeConfig`]) before the rest of the route runs: the form
    /// the visitor filled in is read for what it is only once a browser has spent a moment computing. `payload` is what the
    /// ALTCHA widget sends (a text: base64 of a JSON). A solution that is missing, malformed, wrong, expired or already used
    /// ends the route with a 400. A solution is accepted once, for all the replicas, in the transaction of the handler.
    /// Routes only, in a service that serves a challenge.
    #[serde(rename_all = "camelCase")]
    VerifyChallenge {
        id: String,
        payload: Expr,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Asks whether a **feature flag** is on for a subject (an account, a company): the way to ship code dark, turn it on for a few
    /// and then for all, and turn it off again, **without deploying**. The flag lives in the table `feature_flags` of the service's
    /// database, which an operator changes with one statement (`UPDATE feature_flags SET rollout_percent = 25 WHERE key = 'x'`); the
    /// step only says what it starts from when the table has no row for the key yet (`enabled`, `rollout`: the row is then
    /// written, and never overwritten by a deployment). A flag is **on** for a subject when it is enabled, every one of its
    /// `rules` matches the `properties` the step gives (`plan` in `pro`, `team`...), and the subject falls in the share of the
    /// rollout: the subject and the key are hashed to a number from 0 to 99, so **the same subject always gets the same
    /// answer**, and raising the percentage only adds subjects, it never takes one away. With `variants` in the row (`blue` 50,
    /// `red` 50) the subjects that are on get one of them, as stably. `bind` receives the answer (a bool), `variantBind` the
    /// variant (a text; empty when the flag is off or has none).
    #[serde(rename_all = "camelCase")]
    Flag {
        id: String,
        /// The flag: `new_checkout`, `beta.search`.
        key: String,
        /// Who is asked about (a text): what the rollout is stable for.
        subject: Expr,
        /// What the rules of the flag can look at: `plan = "pro"`, `country = "FR"`. Plain values, named.
        #[serde(default)]
        properties: Vec<Assignment>,
        /// Whether the flag is on when the table has no row for it yet (it is written then, so it can be changed).
        #[serde(default)]
        enabled: bool,
        /// The share of subjects it is on for when the table has no row yet: 0 to 100.
        #[serde(default = "default_flag_rollout")]
        rollout: u8,
        bind: String,
        #[serde(default)]
        variant_bind: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Writes what happened to the audit journal: who (`actor`) did what (`action`, `invoice.issued`) to what (`targetType` and
    /// `target`), for which company (`tenant`), with the values `before` and `after` the change. A row of the table
    /// `audit_events` of the service's database, written **in the transaction of the handler**: the change and its trace commit
    /// together, or neither does, so the journal never tells of something that did not happen nor misses something that did. The
    /// table is **append-only**: a trigger refuses an update and a delete. The values are plain (text, number, bool, uuid), named
    /// (`status = "draft"`); the fields whose value is not the same before and after are kept apart (`changed`).
    #[serde(rename_all = "camelCase")]
    Audit {
        id: String,
        /// What was done: `domain.action`, lowercase letters, digits and `_.-` (`invoice.issued`, `member.removed`).
        action: String,
        /// The kind of thing it was done to: `invoice`, `member` (the same spelling everywhere).
        target_type: String,
        /// Which one: its identifier (a text).
        target: Expr,
        /// Who did it: the account, the API key, the job (a text).
        actor: Expr,
        /// For which company; left out, the entry is not any company's.
        #[serde(default)]
        tenant: Option<Expr>,
        /// The values before the change, one `name = value` each.
        #[serde(default)]
        before: Vec<Assignment>,
        /// The values after the change, one `name = value` each.
        #[serde(default)]
        after: Vec<Assignment>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Reads the journal of a company, **newest first**, a page at a time. `tenant` is required: a company reads its own entries and
    /// no one else's. Filtered by `targetType`, `target` and `action` when given. `bind` receives the entries, a list of the API
    /// schema `AuditEntry` (`id`, `at`, `actor`, `action`, `target_type`, `target_id`, `before`, `after`: texts, `before` and `after`
    /// being JSON, and `changed`: a list of texts, and `id` a number); `nextCursorBind` the `cursor` of the next page (an optional
    /// int64, absent on the last one): to be given back as `cursor` to read the entries older than the last of this page.
    #[serde(rename_all = "camelCase")]
    AuditRead {
        id: String,
        tenant: Expr,
        #[serde(default)]
        target_type: Option<Expr>,
        #[serde(default)]
        target: Option<Expr>,
        #[serde(default)]
        action: Option<Expr>,
        /// The `id` of the last entry already read (an `int64`); left out, the newest.
        #[serde(default)]
        cursor: Option<Expr>,
        /// Entries in a page: 1 to 200, 50 by default.
        #[serde(default = "default_audit_page")]
        limit: u32,
        bind: String,
        #[serde(default)]
        next_cursor_bind: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// The next number of a sequence **without gaps**, for what the law asks to be numbered one after the other (invoices, credit
    /// notes): 1, 2, 3... In the table `number_sequences` of the service's database, in the transaction of the handler: the row of
    /// the sequence is locked until the transaction ends, so two runs cannot get the same number, and a run that fails gives its
    /// number back (the next one gets it), which a database sequence (`SERIAL`) never does. The price: runs that number the same
    /// sequence and scope wait for one another, so number at the **end** of the run, right before the write. `scope` makes one
    /// sequence per value (a company, a year: `2026`): each counts from `start`. `bind` receives the number (an `int64`).
    #[serde(rename_all = "camelCase")]
    NextNumber {
        id: String,
        /// The sequence: `invoices`, `credit_notes`.
        sequence: String,
        /// What the numbering is kept apart by (a text: the company, the year); left out, one for the whole service.
        #[serde(default)]
        scope: Option<Expr>,
        /// The first number of a sequence (1 by default).
        #[serde(default = "default_sequence_start")]
        start: i64,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Records a use of a meter for a tenant: `amount` units of `key` (API calls, seats, megabytes) in the table
    /// `usage_events` of the service's database, in the transaction of the handler, so that the use and what it pays for commit
    /// together. A negative amount gives units back (a seat released). With `idempotency_key`, a second use with the same text
    /// is ignored, so that a retried request or a redelivered event counts once.
    #[serde(rename_all = "camelCase")]
    Meter {
        id: String,
        /// The meter: `api_calls`, `seats`, `storage_mb`.
        key: String,
        /// Who is metered, as text: a company, an account.
        tenant: Expr,
        /// How many units (an `int64`).
        amount: Expr,
        #[serde(default)]
        idempotency_key: Option<Expr>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Refuses the request, with a 429 and a `Retry-After` (the seconds until the period ends), when the tenant's use of the
    /// meter over the period, plus `wanted`, would pass `limit`. The limit comes from the plan: a literal, or a value the flow
    /// read. Two requests of the same tenant cannot both take the last unit: the check holds a lock on the meter and the tenant
    /// until the transaction ends, so put the `meter` that follows it in the same run. Routes only.
    #[serde(rename_all = "camelCase")]
    CheckQuota {
        id: String,
        key: String,
        tenant: Expr,
        /// The ceiling over the period (an `int64`).
        limit: Expr,
        /// The period the use is added up over: calendar periods in UTC, or everything since the start.
        #[serde(default)]
        period: UsagePeriod,
        /// How many units this request is about to use (an `int64`, 1 when it is left out).
        #[serde(default)]
        wanted: Option<Expr>,
        /// Receives what is left after this request (an `int64`): for a header, or a message.
        #[serde(default)]
        bind: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// A query on a table of the service's database, in the transaction of the handler. A
    /// `Select` binds `bind`, typed after the ticked columns: that is what the next steps read.
    #[serde(rename_all = "camelCase")]
    Sql {
        id: String,
        op: SqlOp,
        table: String,
        /// Select: the variable receiving the row (or, with `many`, the list of rows).
        #[serde(default)]
        bind: Option<String>,
        /// Select: the columns to read.
        #[serde(default)]
        columns: Vec<String>,
        /// Select: every matching row (a list, which needs `into`) instead of exactly one.
        #[serde(default)]
        many: bool,
        /// Select: convert the rows into this schema (same-named columns fill its fields).
        #[serde(default)]
        into: Option<String>,
        /// `WHERE`, all the conditions together.
        #[serde(default, rename = "where")]
        conditions: Vec<SqlCondition>,
        /// Insert and update: the value of each column.
        #[serde(default)]
        values: Vec<Assignment>,
        #[serde(default)]
        order_by: Option<String>,
        #[serde(default)]
        descending: bool,
        #[serde(default)]
        limit: Option<u32>,
        /// One row expected and none found: the answer, instead of the 404 of the table.
        #[serde(default)]
        missing: Option<SqlMissing>,
        /// Select of one row: no row is not an error. This variable (a `bool`) says whether there was one, and `bind` is then
        /// the empty row (empty texts, zeros, absent optional fields): a login in constant time, an object that may not exist.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        found_bind: Option<String>,
        /// Select: other tables of the service joined to `table`. Their columns are then written `table.column` (in
        /// `columns`, `where`, `orderBy`, `thenBy`), and the rule of each table (tenant, soft delete) applies to it too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        joins: Vec<SqlJoin>,
        /// Select: the name of the field a column gives in the row, instead of the column name (or `table_column` for a
        /// joined one): `known_accounts.email` → `email`. The key is one of `columns`.
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        column_as: std::collections::BTreeMap<String, String>,
        /// Select: more sort keys, after `orderBy`. Like it, each names a column, or a computed field or an aggregate per
        /// row by its `field`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        then_by: Vec<SqlSort>,
        /// Select: the first sort key picked by the request in a closed list, `orderBy` being the one used when it gives
        /// none. `thenBy` follows it. Not with a `cursor`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        order_from: Option<SqlOrderFrom>,
        /// Select, a list: the page size asked by the flow (a request field). It is held between 1 and `limit`, which is
        /// then the largest page and the size when the flow gives none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit_from: Option<Expr>,
        /// Select, a list: how many rows to skip (a request field), at most 1 000 000. Prefer `cursor` on big tables: an
        /// offset makes the database read and drop every skipped row.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<Expr>,
        /// Select, a list: keyset pagination. One value per sort key (`orderBy` then `thenBy`), those of the last row of
        /// the previous page; only the rows after it are read. An absent (optional) value reads the first page. The sort
        /// columns must not be nullable, and the last one should make the order total (a unique column).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cursor: Vec<Expr>,
        /// Select, a list: a variable (int64) receiving the number of rows that match, whatever the page.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total_bind: Option<String>,
        /// Select, a list: a variable (bool) that says whether a row follows this page.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        more_bind: Option<String>,
        /// Select, a list converted `into` a schema: a variable receiving the last row of the page (empty if none), to
        /// read the values of the next cursor.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_bind: Option<String>,
        /// Upsert: the columns of the unique key (`ON CONFLICT (...)`). A row that already holds this key is updated
        /// with the other `values` instead of failing, except its primary key, which it keeps; with nothing else to set,
        /// it is left as it is. A column to write on insert only is left out of `values` and takes its `default`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        conflict: Vec<String>,
        /// Select converted `into` a schema: fields computed by the database from the columns of the row
        /// (`available = quantity - reserved`, a boolean, a value picked after thresholds). The field may be nested
        /// (`stock.available`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        computed: Vec<SqlComputed>,
        /// Select converted `into` a schema: for each row, a number computed over the rows of another table that point to
        /// it (how many lines, the sum of their amounts), in the same query.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        aggregates: Vec<SqlAggregate>,
        /// Select, count, aggregate: only the rows for which this boolean holds, on top of `where`: a column compared
        /// with another (`quantity < alert_stock`). In a select it may also name a computed field or an aggregate per
        /// row by its `field` (`on_hand < alert_stock`, `on_hand` a sum over another table). The page, `totalBind`,
        /// `moreBind` and the cursor only see the rows kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filter: Option<SqlExpr>,
        /// Select: lock the rows read until the transaction ends, so that what the next steps copy from them stays true.
        /// Only the rows of `table` are locked, not those of its joins or `children`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lock: Option<SqlLock>,
        /// Select converted `into` a schema: for each row, the list of the rows of another table that point to it, read in
        /// one query for the whole page (never one per row). Each fills a repeated field of the schema.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        children: Vec<SqlChild>,
        /// Aggregate: the keys the rows are grouped by (`GROUP BY`): one result row per distinct value. Without any, the
        /// whole selection gives one row.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        group_by: Vec<SqlComputed>,
        /// Aggregate: what is computed over each group (`count`, `sum`, `min`, `max`, `avg`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        measures: Vec<SqlMeasure>,
        /// Aggregate with one key and one measure: bind a dictionary (`{ "draft": 3, "confirmed": 7 }`, a `map` of the
        /// measure's type) instead of a list of rows.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        dictionary: bool,
        /// Insert, upsert, update, delete, in a route: what is answered when the database refuses the write because it would
        /// break this constraint, instead of the 409 every route gives by default (`DEJA_UTILISE` for a value already used,
        /// `REFERENCE_EN_CONFLIT` for a foreign key). The transaction is undone, events included. No `count` is needed before
        /// the write: two requests could both pass it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        on_conflict: Vec<SqlOnConflict>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Hashes a password with argon2id, off the async runtime (it is slow on purpose). The PHC string
    /// (`$argon2id$...`) is what gets stored.
    #[serde(rename_all = "camelCase")]
    HashPassword {
        id: String,
        input: Expr,
        bind: String,
        /// Judge the password as it goes by, without refusing it: tells the visitor it is weak (`passwordStrength` refuses).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weakness: Option<Weakness>,
        /// At most this many of these running at the same time in an instance: the work costs memory (argon2 takes 19 MiB
        /// per hash) or processor, and a burst of requests would otherwise take all of it at once. The next ones **wait their
        /// turn** (the work is local and always ends, so a queue is worth it, unlike the bulkhead of a call to a service that may
        /// be down); one that has waited `LIMIT_WAIT_MS` (10 seconds by default), or finds `LIMIT_MAX_WAITING` of them (32 per
        /// place by default) waiting already, is a `503` with a `Retry-After`. Left out, the
        /// step is not limited.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_concurrent: Option<u32>,
        /// The steps of the service that name the same group share its places (they must ask for the same `maxConcurrent`):
        /// `hashPassword` and `verifyPassword` in the group `argon2` with 4 places never run more than 4 hashes between them.
        /// Left out, the step has places of its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        concurrency_group: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Checks a password against a stored hash into a `bool`. `stored` may be absent (an unknown
    /// account): the check then runs against a dummy hash, so that it takes as long as a real
    /// refusal and the delay does not tell which accounts exist.
    #[serde(rename_all = "camelCase")]
    VerifyPassword {
        id: String,
        password: Expr,
        stored: Expr,
        bind: String,
        /// Judge the password once it is right (a wrong one is not judged), without refusing the login: a way to tell the
        /// person to change a weak password.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weakness: Option<Weakness>,
        /// When the password is wrong: publish an audit event, then refuse (`401 invalid credentials` unless `fail` says
        /// otherwise). Left out, the step binds `false` and the flow goes on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_fail: Option<OnFail>,
        /// At most this many of these running at the same time in an instance, the next ones waiting their turn (see
        /// `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_concurrent: Option<u32>,
        /// The steps of the service that name the same group share its places (see `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        concurrency_group: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Issues an API key to a client that is a machine, not a person: `sbk_<id>_<secret>`, a readable prefix and an id (what the
    /// client and the lists name), then 256 random bits. Only the SHA-256 of the secret is stored (it is random enough for a fast
    /// hash), in the table `api_keys` of the service's database, in the transaction of the handler, with who the key is for
    /// (`owner`: a company, an account), a name, its `scopes` and, if asked, when it expires. `bind` receives the whole key, **which
    /// cannot be found again**: it is shown once, in the answer. `keyIdBind` receives the id, to name the key afterwards.
    #[serde(rename_all = "camelCase")]
    ApiKeyCreate {
        id: String,
        owner: Expr,
        /// What the key is called: « invoicing robot ».
        name: Expr,
        /// What the key may do: names the routes that check it ask for (`orders:read`). Lowercase letters, digits, `_.:-`.
        #[serde(default)]
        scopes: Vec<String>,
        /// Seconds the key is valid from now (an `int64`); left out, it does not expire.
        #[serde(default)]
        expires_in_secs: Option<Expr>,
        bind: String,
        #[serde(default)]
        key_id_bind: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Authenticates a client by its API key (`key`: the text it sent, in a header: the field of the request reads it; a
    /// `Bearer ` in front is taken off). A key that is missing, malformed, unknown, wrong, revoked or expired is a 401, the same
    /// whichever it is (what is wrong stays in the logs); a good key without the `scope` asked is a 403. `bind` receives the
    /// owner of the key (text), what the route then acts for; `keyIdBind` the id. The time of the last use is kept, at most once
    /// a minute per key. Routes only.
    #[serde(rename_all = "camelCase")]
    ApiKeyVerify {
        id: String,
        key: Expr,
        /// What the route needs the key to be allowed: one of its scopes.
        #[serde(default)]
        scope: Option<String>,
        bind: String,
        #[serde(default)]
        key_id_bind: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Revokes a key: from then on it is a 401. A key is revoked once (a 404 for one that is unknown or already revoked). With
    /// `owner`, only a key of that owner can be: a company revokes its own keys and no one else's. Routes only.
    #[serde(rename_all = "camelCase")]
    ApiKeyRevoke {
        id: String,
        key_id: Expr,
        #[serde(default)]
        owner: Option<Expr>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Refresh tokens that work once, in families. Without `token` it **starts a family**: a first refresh token for
    /// `subject` (at a login), valid `ttlSecs` seconds. With `token` (the one the client presents) it **rotates**: the token is
    /// spent, a new one of the same family is issued into `bind` (the client keeps only the new one) and the subject of the
    /// family into `subjectBind`, which the flow signs the new access token for. Only the SHA-256 of a token is stored (table
    /// `refresh_tokens`, in the transaction of the handler). A token that is unknown, expired or of a revoked family is a
    /// `401 invalid refresh token`. A token **already spent** was stolen or copied: the whole family is revoked (committed, a
    /// plain refusal would undo it), `onReplay` publishes the audit event and answers (`fail`, else the same 401). Routes only.
    #[serde(rename_all = "camelCase")]
    RefreshRotate {
        id: String,
        /// The refresh token the client presents; left out, a new family is started.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<Expr>,
        /// Whom a new family is for (a text: an account id). Only when `token` is left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject: Option<Expr>,
        /// Seconds the new token is valid.
        ttl_secs: u32,
        /// Receives the new refresh token (a text, shown once).
        bind: String,
        /// Receives the subject of the family (rotation only); also readable in the `publish` of `onReplay`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject_bind: Option<String>,
        /// A spent token was presented again (rotation only): publish an audit event, then answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_replay: Option<OnFail>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Ends a refresh token family (a logout): the family of the presented token is revoked, so no token of it works any more.
    /// Idempotent: a token that is unknown, expired or of a family already revoked changes nothing and is not an error (a
    /// logout must always succeed). With `subject`, only a family of that subject is revoked (a user ends their own sessions).
    /// Same table as `refreshRotate` (`refresh_tokens`, in the transaction of the handler). Routes only.
    #[serde(rename_all = "camelCase")]
    RefreshRevoke {
        id: String,
        /// The refresh token the client presents.
        token: Expr,
        /// Only a family of this subject (a text: an account id) is revoked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject: Option<Expr>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Reads an object of the **cache** (DragonflyDB, Valkey or Redis: `DRAGONFLY_URL`), kept by `cacheSet` under `key`.
    /// `bind` receives the object (a `schema`, an API schema) and `foundBind` whether it was there: on a miss `bind` is the
    /// empty schema, and the flow reads the database then keeps the object (`cacheSet`). An object the cache does not have,
    /// that expired, that no longer reads as the schema (it changed), or a cache that does not answer within 250 ms are all a
    /// miss: the cache never fails a request.
    #[serde(rename_all = "camelCase")]
    CacheGet {
        id: String,
        /// The key (a text): `me:{claims.sub}`.
        key: Expr,
        /// The API schema of the object.
        schema: String,
        /// Receives the object (the empty schema on a miss).
        bind: String,
        /// Receives whether the object was in the cache (a `bool`).
        found_bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Keeps an object (a value of an API schema) in the cache under `key`, for `ttlMs` milliseconds: more than 0, less than a
    /// month ([`CACHE_TTL_MAX_MS`]); a cache entry always expires. What was under the key is replaced. Written **once the flow has
    /// committed** (never for a run that fails), best effort: a cache that does not answer is logged, the request succeeds.
    #[serde(rename_all = "camelCase")]
    CacheSet {
        id: String,
        key: Expr,
        /// The API schema of the object.
        schema: String,
        /// The object: a value of `schema` (a variable, a row read `into` it).
        value: Expr,
        /// Milliseconds the object is kept, `1` to `CACHE_TTL_MAX_MS - 1`.
        ttl_ms: u64,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Changes some fields of an object of the cache, the others and its expiry are kept: after a `PATCH` that changed the
    /// name, only the name. Nothing is written when the cache does not hold the key (it expired, or was purged): the next
    /// read fills it from the database. Written once the flow has committed, best effort, like `cacheSet`.
    #[serde(rename_all = "camelCase")]
    CacheUpdate {
        id: String,
        key: Expr,
        /// The API schema of the object, the one of the `cacheSet` that kept it.
        schema: String,
        /// The fields to change and their new values.
        #[serde(default)]
        fields: Vec<Assignment>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Purges an object of the cache (invalidation): the next `cacheGet` of the key is a miss, and the flow reads the
    /// database again. Written once the flow has committed, best effort, like `cacheSet`.
    #[serde(rename_all = "camelCase")]
    CacheDelete {
        id: String,
        key: Expr,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Keeps a document in a search index of the service ([`SearchIndex`], Meilisearch): `value` is a value of the schema of
    /// the index, and replaces the document that has the same key. Queued **in the transaction of the handler** and sent by
    /// a task of the service: a run that fails indexes nothing, one that commits always ends up indexed, even when
    /// Meilisearch is away for a while. To run after the write that changed the row.
    #[serde(rename_all = "camelCase")]
    SearchPut {
        id: String,
        /// The name of the index.
        index: String,
        /// The document: a value of the schema of the index (a variable, a row read `into` it).
        value: Expr,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Removes a document from a search index, by its key. Queued in the transaction of the handler, like `searchPut`.
    /// Removing a document the index does not have is not an error.
    #[serde(rename_all = "camelCase")]
    SearchDelete {
        id: String,
        index: String,
        /// The key of the document: a value of the type of the key field of the index.
        document: Expr,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Searches an index: `bind` receives the documents that match `query` (a text, as a person types it: typos are
    /// forgiven, the best match comes first), as a list of the schema of the index, and `totalBind` how many match in all
    /// (an estimate). `filters` narrows the search to the documents whose fields have these values (all of them; the
    /// fields are `filterable` ones of the index): **always filter on the tenant** in a multi-tenant service. An empty
    /// `query` lists the documents. Meilisearch being away is a `503` (`RECHERCHE_INDISPONIBLE`) with a `Retry-After`.
    #[serde(rename_all = "camelCase")]
    SearchQuery {
        id: String,
        index: String,
        /// What is looked for (a text).
        query: Expr,
        /// `field = value` conditions that must all hold, on filterable fields of the index.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        filters: Vec<Assignment>,
        /// A sortable field of the index to sort by, instead of the best match first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sort: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        descending: bool,
        /// How many documents at most (a whole number, 1 to 1000; 20 by default).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<Expr>,
        /// How many documents to skip (a whole number; 0 by default).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<Expr>,
        /// Receives the documents: a list of the schema of the index.
        bind: String,
        /// Receives how many documents match in all (an `int64`, an estimate).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total_bind: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Judges a password before it is hashed: how easy it is to guess (zxcvbn: dictionaries, keyboard patterns, dates, repeats,
    /// l33t, and the `inputs` of this account: the e-mail, the name) and, with `refuseBreached`, whether it is in a known data
    /// breach (the first five characters of its SHA-1 are sent to the Pwned Passwords range API, never the password). Under
    /// `minScore` (0 to 4, 3 by default) or breached, the route ends with a 400. `bind` receives the score (an `int32`). Routes only.
    /// In a project that names the refused fields ([`Project::names_refused_fields`]) the 400 is told like theirs: the field of the
    /// request, the rule `passwordStrength`, and a `reason` that does not change, in the language of the project.
    #[serde(rename_all = "camelCase")]
    PasswordStrength {
        id: String,
        password: Expr,
        /// The lowest score accepted: 0 too guessable, 1 very guessable, 2 somewhat, 3 safely unguessable, 4 very unguessable.
        #[serde(default = "default_min_score")]
        min_score: u8,
        /// Texts the password must not be made of: the e-mail address, the name of the account.
        #[serde(default)]
        inputs: Vec<Expr>,
        /// Refuse a password found in a known breach. If the range API cannot be reached the password is let through (and the
        /// log says so): a service must not stop signing people up because another one is down.
        #[serde(default)]
        refuse_breached: bool,
        /// Shortest and longest accepted, in characters as typed (no trim), checked before the score: a 400 with `code`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_length: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_length: Option<u32>,
        /// The stable machine code of the refusals (`MOT_DE_PASSE_INVALIDE` for a length when unset; none on the others,
        /// or `CHAMP_INVALIDE` in a project that names the refused fields).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(default)]
        bind: Option<String>,
        /// At most this many of these running at the same time in an instance, the next ones waiting their turn (see
        /// `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_concurrent: Option<u32>,
        /// The steps of the service that name the same group share its places (see `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        concurrency_group: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// 256 random bits as 64 hexadecimal characters: a session, e-mail or reset token.
    #[serde(rename_all = "camelCase")]
    RandomToken {
        id: String,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// SHA-256 of a text as 64 hexadecimal characters. A token is already random: only its hash is stored.
    #[serde(rename_all = "camelCase")]
    Sha256 {
        id: String,
        input: Expr,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Signs an access token with Ed25519 (EdDSA). The claims are the author's (`sub`, `tid`, `roles`...) plus `iss`, `iat`
    /// and `exp` (now + `ttl_secs`), which cannot be overridden. The seed is 32 bytes as 64 hexadecimal characters in the
    /// environment variable `key_env`. The variable `bind` receives the token, a text.
    #[serde(rename_all = "camelCase")]
    SignJwt {
        id: String,
        key_env: String,
        issuer: String,
        ttl_secs: u32,
        claims: Vec<Assignment>,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Checks a token: the algorithm is EdDSA only, the issuer, `exp` (5 seconds of tolerance) and `sub` are required,
    /// and the key is picked by the `kid` of the token. Anything wrong is the same 401. `bind` receives the claims as
    /// the API schema `schema`, which lists the claims the flow reads (`sub`, `roles`...): a claim the token lacks has
    /// the default value of its field.
    #[serde(rename_all = "camelCase")]
    VerifyJwt {
        id: String,
        /// The token: a text, or an `Authorization` header when `bearer` is set.
        token: Expr,
        /// The token is the value of an `Authorization: Bearer <token>` header: the prefix is taken off.
        #[serde(default)]
        bearer: bool,
        source: JwksSource,
        issuer: String,
        schema: String,
        bind: String,
        /// A token signed by the same keys for another issuer (a restricted token: password change required) is
        /// answered with this status, message and machine code instead of the generic 401. Its signature, its
        /// expiry and its `sub` are still checked: anything else stays the 401.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        other_issuer: Option<OtherIssuer>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Publishes the public keys of these seeds as a JWKS (RFC 7517), into a variable of the API schema `Jwks`
    /// (`keys`: a list of `Jwk`: `kty`, `crv`, `alg`, `kid`, `x`). The first seed signs: a rotation puts the new one
    /// first and keeps the old one listed until the tokens it signed have expired. Nothing private is ever published.
    #[serde(rename_all = "camelCase")]
    Jwks {
        id: String,
        key_envs: Vec<String>,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// AES-256-GCM of a text, for what is stored at rest (a TOTP secret, an API token). The key is 32 bytes as 64
    /// hexadecimal characters in the environment variable `key_env`. The result is `hex(nonce || ciphertext)` with
    /// a random nonce, so the same text never gives the same result twice.
    #[serde(rename_all = "camelCase")]
    Encrypt {
        id: String,
        key_env: String,
        input: Expr,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// The text an `Encrypt` step sealed. A wrong key, a truncated or an altered value is an internal error (500):
    /// what is stored was not written by this service, or has been tampered with.
    #[serde(rename_all = "camelCase")]
    Decrypt {
        id: String,
        key_env: String,
        input: Expr,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Starts the enrolment of an authenticator app (TOTP, RFC 6238: SHA-1, 6 digits, 30 seconds): a random secret,
    /// sealed with AES-256-GCM under `key_env` for storage (it must be readable again to check a code, so it is
    /// encrypted, never hashed). `bind` receives the API schema `TotpSetup`: `sealed` (what to store), `otpauth_url`
    /// (the client draws the QR code from it) and `secret` (base32, to type by hand). Neither the URL nor the secret
    /// is stored: they are shown once.
    #[serde(rename_all = "camelCase")]
    TotpGenerate {
        id: String,
        key_env: String,
        /// Shown by the authenticator app next to the account.
        issuer: String,
        /// The account label in the app, usually the e-mail address.
        account: Expr,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Checks a TOTP code against the sealed secret. The code of the previous, current or next 30 seconds is
    /// accepted (clock drift), every one is compared in constant time, and a code is **accepted once**: it must be for
    /// a time step newer than the last one accepted for `account`, recorded atomically, so a replay (or two requests
    /// racing with the same code) is refused. A wrong, replayed or malformed code is the same `401 invalid code`.
    /// Routes only. Limit the attempts with a `rateLimit` before it.
    #[serde(rename_all = "camelCase")]
    TotpVerify {
        id: String,
        key_env: String,
        /// The text a `totpGenerate` step sealed.
        sealed: Expr,
        code: Expr,
        /// Whose last accepted time step is kept: an id, not an e-mail that can change.
        account: Expr,
        /// When the code is refused: publish an audit event (committed), then answer `fail` or the usual 401.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_fail: Option<OnFail>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Issues `count` recovery codes (`XXXXX-XXXXX`, 40 random bits each) for `account`, replacing the ones it had. Only
    /// their hashes are stored; `bind` receives the codes, a list of texts, to show once.
    #[serde(rename_all = "camelCase")]
    RecoveryCodes {
        id: String,
        account: Expr,
        count: u32,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Spends a recovery code of `account`, entered with or without the dash, in any case: it works once. Anything
    /// else is a `401 invalid code`. Routes only.
    #[serde(rename_all = "camelCase")]
    RecoveryCodeUse {
        id: String,
        account: Expr,
        code: Expr,
        /// When the code is refused: publish an audit event (committed), then answer `fail` or the usual 401.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_fail: Option<OnFail>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// First request of registering a passkey (WebAuthn) for `account`, who is already authenticated: a challenge for the
    /// browser. `bind` receives the API schema `PasskeyChallenge`: `state_id` (given back to `passkeyRegisterFinish`) and
    /// `options` (JSON for `navigator.credentials.create`). A device the account already has is excluded. The site
    /// address, which is the relying party, is read from the environment variable `APP_URL`, unless `app_url` names the
    /// origin of the request (see below). Routes only.
    ///
    /// **Several frontends.** `app_url`, on this step and the three others, is an optional expression for the origin
    /// the request comes from (`https://app.example.com`), evaluated per request, for example from a header or a field
    /// that names the frontend. It is used only when it is `APP_URL` or listed in the environment variable
    /// `WEBAUTHN_ALLOWED_ORIGINS` (origins separated by commas): any other value is a `400` (`401` on a login's end). The
    /// origin a challenge was started for is kept with it and the end step checks the answer against that one; an
    /// `app_url` there that names another origin is refused. To share passkeys between subdomains, set
    /// `WEBAUTHN_RP_ID` to their parent domain (`example.com`): every origin must then be that domain or one of its
    /// subdomains, and an answer from any of the listed origins is accepted. Without it, each origin is its own relying
    /// party.
    #[serde(rename_all = "camelCase")]
    PasskeyRegisterStart {
        id: String,
        /// A stable id of the account, not something that can change like an e-mail address.
        account: Expr,
        /// What the device shows for the account: an e-mail address or a user name.
        name: Expr,
        /// The origin of the request; absent: `APP_URL`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_url: Option<Expr>,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Second request: checks the answer of the browser (`credential`, the JSON it produced, as a text) against the
    /// challenge `state_id`, which must have been started for `account`, and stores the passkey. A challenge works once
    /// and for five minutes. Anything wrong, or a device already registered, is a `400 invalid passkey`. Routes only.
    #[serde(rename_all = "camelCase")]
    PasskeyRegisterFinish {
        id: String,
        state_id: Expr,
        credential: Expr,
        account: Expr,
        /// The origin of the request; absent: the one the challenge was started for. When given, it must be that one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_url: Option<Expr>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// First request of logging in with a passkey, into a variable of the schema `PasskeyChallenge` (`options` is for
    /// `navigator.credentials.get`). With an `account`, the challenge is for the passkeys of that account; an account
    /// without any is a `401 invalid passkey`, which tells whether it has one. Without `account` (a discoverable login,
    /// no identifier asked), the challenge names nobody: the device offers its passkeys for the site and the account is
    /// the one that owns the passkey it signs with (`passkeyLoginFinish` gives it back); only passkeys registered with
    /// `passkeyRegisterStart` can be found so. Either way, limit the attempts with a `rateLimit` before it. Routes only.
    #[serde(rename_all = "camelCase")]
    PasskeyLoginStart {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<Expr>,
        /// The origin of the request; absent: `APP_URL`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_url: Option<Expr>,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Second request: checks the answer of the browser against the challenge `state_id` (once, within five minutes)
    /// and gives back, as a text, the account the challenge was started for (for a discoverable login, the account that
    /// owns the passkey the device signed with); the signature counter of the passkey is
    /// kept up to date. Anything wrong is the same `401 invalid passkey`. Routes only.
    #[serde(rename_all = "camelCase")]
    PasskeyLoginFinish {
        id: String,
        state_id: Expr,
        credential: Expr,
        /// The origin of the request; absent: the one the challenge was started for. When given, it must be that one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_url: Option<Expr>,
        bind: String,
        /// What a refusal does before it answers: publish an event (committed, with the challenge spent) and/or answer
        /// something else than the 401. The account is not known then: `bind` cannot be read here.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_fail: Option<OnFail>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Recognises an image from its first bytes (never from the `Content-Type` a client sends, which decides what is
    /// served later). `input` is the image in base64, as a client sends a file in JSON; it must not be empty or above
    /// `max_bytes` once decoded, and must be one of `allow`: there is no SVG, which can carry a script. `bind` receives
    /// the media type (`image/png`, `image/jpeg`). Anything else is a `400`. Routes only; the body limit of the route is
    /// raised to fit.
    #[serde(rename_all = "camelCase")]
    ImageSniff {
        id: String,
        input: Expr,
        allow: Vec<ImageKind>,
        max_bytes: u32,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Reads one sheet of an Excel workbook (`.xlsx`) into a list of `schema`. `input` is the file in base64, as a client
    /// sends a file in JSON or as `objectGet` gives it: at most `maxBytes` once decoded, and nothing else than an `.xlsx`
    /// (an `.xls`, a workbook protected by a password, a damaged file are a `400`). An `.xlsx` is a zip archive: what it
    /// inflates to is counted as it is read and stopped at `maxUnzippedBytes`, and at most `maxCells` cells are read, one
    /// by one (a cell forgotten at the far end of the sheet costs one cell, not a grid). No macro is run, no link followed.
    ///
    /// `layout` says how the sheet is read. `table`: the line `headerRow` names the columns (any order, extra columns
    /// ignored), each following line that is not empty is one item; a field takes the column whose header is its JSON
    /// name, or the one a `fields` entry gives it. `crosstab`: `headerRows` header lines from `headerRow`, `labelColumns`
    /// label columns from `labelColumn`, and **one item per filled cell** where they cross; `fields` says which label,
    /// which header or the cell itself fills each field. `cell` (`C3`) says where an item comes from.
    ///
    /// A merged cell gives its value to every cell it covers in the headers, the labels and the columns of a table; a
    /// merged cell of the body of a crosstab counts once in each column it covers. A date is read as `2027-01-04`, an hour
    /// as `05:25`, both without a time zone; a text is kept as it is written, without the spaces around it. A formula is
    /// read as its last computed result.
    ///
    /// A cell that cannot be read (a formula with no result, an error such as `#N/A`, a value that is not of the type of
    /// its field, a required field left empty) is refused. `allOrNothing` answers a `400` that names them all (50 at most:
    /// sheet, cell, why); `partial` keeps the other items and binds the refused cells to `rejectedBind`, a list of
    /// `rejectedSchema` (three texts: `sheet`, `cell`, `message`). The rules of `schema` are not checked: they are those
    /// of a request. Routes only; the body limit of the route is raised to fit.
    #[serde(rename_all = "camelCase")]
    XlsxRead {
        id: String,
        input: Expr,
        max_bytes: u32,
        /// The name of the sheet (a text). Left out: the first sheet that is visible.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sheet: Option<Expr>,
        #[serde(default, skip_serializing_if = "is_default_xlsx_layout")]
        layout: XlsxLayout,
        /// The first header line, counted from 1 as the spreadsheet does (a whole number; 1 when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        header_row: Option<Expr>,
        /// `crosstab`: how many header lines (a whole number, 1 to 16; 1 when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        header_rows: Option<Expr>,
        /// `crosstab`: the first label column, counted from 1 (`A` is 1; a whole number; 1 when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label_column: Option<Expr>,
        /// `crosstab`: how many label columns (a whole number, 1 to 16; 1 when left out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label_columns: Option<Expr>,
        /// The API schema of one item: single texts, numbers and booleans.
        schema: String,
        /// Where each field is read. `crosstab`: every field; `table`: only those that do not take the column named like them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        fields: Vec<XlsxField>,
        /// What a refused cell does: `allOrNothing` (default) refuses the file, `partial` keeps the rest.
        #[serde(default, skip_serializing_if = "is_default_csv_mode")]
        mode: CsvMode,
        /// Receives the items: a list of `schema`.
        bind: String,
        /// `partial`: the API schema of a refused cell (`sheet`, `cell`, `message`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rejected_schema: Option<String>,
        /// `partial`: receives the refused cells, 50 at most.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rejected_bind: Option<String>,
        /// How many cells of the sheet are read at most (200 000 when left out).
        #[serde(
            default = "default_xlsx_cells",
            skip_serializing_if = "is_default_xlsx_cells"
        )]
        max_cells: u32,
        /// What the archive may inflate to, in bytes (32 MiB when left out).
        #[serde(
            default = "default_xlsx_unzipped_bytes",
            skip_serializing_if = "is_default_xlsx_unzipped_bytes"
        )]
        max_unzipped_bytes: u32,
        /// At most this many of these running at the same time in an instance, the next ones waiting their turn (see
        /// `hashPassword`): a workbook is inflated and read in memory.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_concurrent: Option<u32>,
        /// The steps of the service that name the same group share its places (see `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        concurrency_group: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Stores an object (`body`, in base64, at most 10 MiB) under `key` in a private bucket, named by the environment
    /// variable `bucket_env`. Garage, MinIO or AWS: with the environment variable `S3_ENDPOINT` it is a compatible store
    /// addressed by path, without it AWS; the credentials are the standard `AWS_*` ones. A store that cannot be reached
    /// is a `503`. Put the object first and the database row after (at worst an object the next write replaces).
    #[serde(rename_all = "camelCase")]
    ObjectPut {
        id: String,
        bucket_env: String,
        key: Expr,
        body: Expr,
        /// `type/subtype`, usually what `imageSniff` found.
        content_type: Expr,
        /// At most this many of these running at the same time in an instance, the next ones waiting their turn (see
        /// `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_concurrent: Option<u32>,
        /// The steps of the service that name the same group share its places (see `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        concurrency_group: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Reads an object: `bind` receives it in base64, or nothing when there is none (an optional text). A store that cannot
    /// be reached is a `503`.
    #[serde(rename_all = "camelCase")]
    ObjectGet {
        id: String,
        bucket_env: String,
        key: Expr,
        bind: String,
        /// At most this many of these running at the same time in an instance, the next ones waiting their turn (see
        /// `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_concurrent: Option<u32>,
        /// The steps of the service that name the same group share its places (see `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        concurrency_group: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Deletes an object; one that is not there is not an error. Delete the database row first and the object after (an
    /// object nobody points to is unreadable, a row that points to nothing is not).
    #[serde(rename_all = "camelCase")]
    ObjectDelete {
        id: String,
        bucket_env: String,
        key: Expr,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// A time-limited URL to **read** an object, signed (SigV4) so that the client fetches it straight from the store or
    /// from a CDN in front of it: the bytes never cross the service. `bind` receives the URL (a text). The service only
    /// checks who may read and signs; it does not look whether the object exists (the client gets a 404 from the store).
    /// The host is `S3_PUBLIC_ENDPOINT` when set (the address the client reaches, which may differ from the service's
    /// own `S3_ENDPOINT`), else the store's. `expires_secs` is between 1 second and 7 days.
    #[serde(rename_all = "camelCase")]
    ObjectPresignGet {
        id: String,
        bucket_env: String,
        key: Expr,
        expires_secs: u32,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// A time-limited URL to **write** an object: the client sends it a `PUT` with the file, straight to the store. The
    /// `Content-Type` and the `Content-Length` are part of the signature, so the client must send exactly the type and the
    /// size declared here: `size` (bytes) is checked against `max_bytes` (a `400` above it, or below 1) and any other
    /// body is refused by the store. The type is the client's word, not sniffed: do not serve it back as is for anything
    /// but a download. `bind` receives the URL (a text).
    #[serde(rename_all = "camelCase")]
    ObjectPresignPut {
        id: String,
        bucket_env: String,
        key: Expr,
        content_type: Expr,
        size: Expr,
        max_bytes: u32,
        expires_secs: u32,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Starts a PDF document (an invoice, a credit note, a quote, a delivery note): the PDF steps that follow add their
    /// blocks to it from top to bottom, and `pdfRender` gives the file. The pages break by themselves. The text is set
    /// in Helvetica and can hold the Latin alphabet of Western Europe (accents, `€`); a `\n` in a text is a line break.
    /// The document lives in the flow where it is started: a step nested in a condition or a loop below can add to it.
    #[serde(rename_all = "camelCase")]
    PdfDocument {
        id: String,
        /// The name of the document: the other PDF steps give it in `doc`.
        bind: String,
        #[serde(default)]
        format: PdfFormat,
        /// The long side across.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        landscape: bool,
        /// The margin on the four sides, in millimetres.
        #[serde(default = "default_pdf_margin")]
        margin_mm: u32,
        /// What the reader shows as the name of the document (`Facture F-2026-0042`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<Expr>,
        /// A text written at the foot of every page, centred, in small grey letters: the legal mentions of the seller.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        footer: Option<Expr>,
        /// Writes the number of the page and how many there are (`1 / 3`) at the foot of every page.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        page_numbers: bool,
        /// At most this many of these running at the same time in an instance, the next ones waiting their turn (see
        /// `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_concurrent: Option<u32>,
        /// The steps of the service that name the same group share its places (see `hashPassword`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        concurrency_group: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Adds a paragraph to a PDF document, over the width of the page: a title, an address, a sentence. It is cut into
    /// lines between its words, and at each `\n`. An empty text adds nothing.
    #[serde(rename_all = "camelCase")]
    PdfText {
        id: String,
        /// The document, as `pdfDocument` named it.
        doc: String,
        text: Expr,
        /// The size of the letters, in points.
        #[serde(default = "default_pdf_size")]
        size: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bold: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        italic: bool,
        #[serde(default)]
        align: PdfAlign,
        /// `#rrggbb`; absent: black.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Adds two texts side by side to a PDF document, each in its half of the page: the seller and the buyer of an
    /// invoice, the references and the address. Each is cut into lines in its own half.
    #[serde(rename_all = "camelCase")]
    PdfColumns {
        id: String,
        /// The document, as `pdfDocument` named it.
        doc: String,
        left: Expr,
        right: Expr,
        /// Where the text of the right half sits: against the middle of the page (`left`) or against the right margin.
        #[serde(default)]
        right_align: PdfAlign,
        /// The size of the letters, in points.
        #[serde(default = "default_pdf_size")]
        size: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bold: bool,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Adds a table to a PDF document: one row per element of a list (the lines of an invoice, read by a `sql` step
    /// or received in the request). `item` names the element in the values of the `columns`. The header is written
    /// again at the top of every page the table reaches, and a row is never cut between two pages.
    #[serde(rename_all = "camelCase")]
    PdfTable {
        id: String,
        /// The document, as `pdfDocument` named it.
        doc: String,
        /// The list the rows come from.
        rows: Expr,
        /// The name of one element of the list, in the values of the columns.
        item: String,
        #[serde(default)]
        columns: Vec<PdfColumn>,
        /// The size of the letters, in points.
        #[serde(default = "default_pdf_table_size")]
        size: u32,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Adds lines of a label and its value to a PDF document, in a block on one side of the page: the totals of an
    /// invoice (`Total HT`, `TVA 20 %`, `Total TTC`), the references of a quote. The label is on the left of the block,
    /// the value against its right edge.
    #[serde(rename_all = "camelCase")]
    PdfFields {
        id: String,
        /// The document, as `pdfDocument` named it.
        doc: String,
        /// `label = value`, one per line; a value is a plain value (a text, a number).
        lines: Vec<Assignment>,
        /// The side of the page the block is on.
        #[serde(default = "default_pdf_fields_align")]
        align: PdfAlign,
        /// The width of the block, in millimetres.
        #[serde(default = "default_pdf_fields_width")]
        width_mm: u32,
        /// The last line in bold, under a rule: the amount to pay.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bold_last: bool,
        /// The size of the letters, in points.
        #[serde(default = "default_pdf_size")]
        size: u32,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Adds an image to a PDF document: a logo, a signature. `image` is a PNG or a JPEG in base64 (what `objectGet`
    /// reads, what a client sends); the transparency of a PNG is kept. It is `width_mm` wide and as high as its
    /// proportions make it. An image that cannot be read fails the flow.
    #[serde(rename_all = "camelCase")]
    PdfImage {
        id: String,
        /// The document, as `pdfDocument` named it.
        doc: String,
        image: Expr,
        /// The width of the image on the page, in millimetres.
        #[serde(default = "default_pdf_image_width")]
        width_mm: u32,
        #[serde(default)]
        align: PdfAlign,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Separates two blocks of a PDF document: a blank space, a line over the width of the page, or a page break.
    #[serde(rename_all = "camelCase")]
    PdfSeparator {
        id: String,
        /// The document, as `pdfDocument` named it.
        doc: String,
        #[serde(default)]
        kind: PdfSeparatorKind,
        /// The height of the space, or of the space the line is in the middle of, in millimetres. A page break has none.
        #[serde(default = "default_pdf_separator_height")]
        height_mm: u32,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Gives the PDF file of a document as it is now: `bind` receives it in base64 (a text), the form `objectPut` stores
    /// (with the type `application/pdf`) and a response carries. The document can still be added to and rendered again.
    #[serde(rename_all = "camelCase")]
    PdfRender {
        id: String,
        /// The document, as `pdfDocument` named it.
        doc: String,
        bind: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Authenticates a webhook by its signature, before the body is read as JSON: an HMAC-SHA256 of
    /// `"{timestamp}.{raw body}"`, sent in `header` as `t=<unix seconds>,v1=<hex>` (Stripe's scheme). A
    /// wrong, missing or stale signature (past `tolerance_secs`, which stops a replay) is a 401. It has
    /// to be the first step of a route, and the secret is read from the environment variable `secret_env`.
    #[serde(rename_all = "camelCase")]
    VerifyHmac {
        id: String,
        header: String,
        secret_env: String,
        #[serde(default = "default_tolerance_secs")]
        tolerance_secs: u32,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Calls an external HTTP API (Stripe, Twilio, any REST service) and binds its answer. The base address is read from
    /// the environment variable `base_url_env` (never from a value of the flow: a request cannot be sent where a client
    /// chose); `path` is the path after it, where each `{variable}` is a value of the flow, percent-encoded as one path
    /// segment. `query`, `headers` and `body` are lists of `name = value`; the `body` is sent as `body_format` (JSON, or
    /// `application/x-www-form-urlencoded` as Stripe and Twilio take it). The secrets of `auth` are read from the
    /// environment. Redirects are not followed. The call runs inside the transaction of the flow: keep `timeout_secs` low,
    /// and call before writing when you can. A request that is not idempotent is only retried with an `idempotency_key`.
    #[serde(rename_all = "camelCase")]
    HttpCall {
        id: String,
        method: HttpMethod,
        /// Environment variable that holds the base URL (`https://api.stripe.com`).
        base_url_env: String,
        /// A service of the project this call goes to, over HTTP inside the stack (the `/mailboxes` of a mail service, an
        /// internal route), instead of an external API. Its address may then be `http://` even with a secret, but only on a
        /// name of the internal network (`http://mta:8083`); the exported stack sets `base_url_env`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        service: Option<String>,
        /// Starts with `/`; `{variable}` placeholders are values of the flow, encoded as a single segment.
        path: String,
        /// Query string parameters, one `name = value` each (a value that is absent is left out).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        query: Vec<Assignment>,
        /// Extra request headers, one `name = value` each.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        headers: Vec<Assignment>,
        /// How the secret is sent: a bearer token, basic authentication or a key in a header. Absent: none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth: Option<HttpAuthKind>,
        /// The environment variable that holds the token (bearer), the user name (basic) or the key (API key).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_env: Option<String>,
        /// Basic authentication: the environment variable that holds the password.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_password_env: Option<String>,
        /// API key: the name of the header that carries it (`X-Api-Key`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_header: Option<String>,
        /// The fields of the request body, one `name = value` each; none: no body.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        body: Vec<Assignment>,
        #[serde(default)]
        body_format: HttpBodyFormat,
        /// Seconds before the call is given up (1 to 30), for each attempt.
        #[serde(default = "default_http_timeout_secs")]
        timeout_secs: u32,
        /// Extra attempts after a timeout, an unreachable host, a 429 or a 502, 503 or 504 (0 to 5), with a growing wait.
        /// `POST` and `PATCH` are retried only with an `idempotency_key`.
        #[serde(default)]
        retries: u8,
        /// Sent as the `Idempotency-Key` header, the same on every attempt: the provider then does the work once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        idempotency_key: Option<Expr>,
        /// The API schema the JSON answer is read into (fields it does not name are ignored).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        response: Option<String>,
        /// The variable that receives the answer, as a `response`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bind: Option<String>,
        /// The variable that receives the HTTP status (an `int32`; `0` when nobody answered).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status_bind: Option<String>,
        /// What a non-2xx answer, a timeout or an unreachable host does.
        #[serde(default)]
        on_error: HttpOnError,
        /// With `on_error` = `fail`: the status the flow ends with (400..=599).
        #[serde(default = "default_http_error_status")]
        error_status: u16,
        /// With `on_error` = `fail`: the fixed text the client is told (a 5xx answers a generic one and logs this).
        #[serde(default = "default_http_error_message")]
        error_message: String,
        /// Cut the calls to this external service while it fails: see [`CircuitConfig`]. Shared by every step that calls the
        /// same base address. An open circuit answers like a call nobody answered (status `0`, so `on_error` decides).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        circuit: Option<CircuitConfig>,
        /// At most this many calls of this step at the same time (a bulkhead): the next one is refused at once, like a call
        /// nobody answered, not queued behind a slow service.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_concurrent: Option<u32>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Ends an HTTP route early with an error status (400..=599) and `{ "error": message }`.
    /// The message is a fixed text, unless `params` gives it values. A 5xx answers a generic one and keeps this in the logs.
    /// What the flow wrote and published is undone: the trace of a refusal goes in the `publish` of this step.
    #[serde(rename_all = "camelCase")]
    Fail {
        id: String,
        status: u16,
        message: String,
        /// A stable machine code (`STOCK_INSUFFISANT`): when set, the body is `{ "code", "message", "error" }`
        /// (`error` repeats the message, for the clients that read the plain form).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        /// The values that say what is refused, by snake_case name: `{ "field": "numero", "value": <expression> }`. The body
        /// carries them (`"params": { "numero": "F-12" }`), and the message quotes them with `{numero}` (`{{` for a brace).
        /// Without any, the message is sent as it is written, braces included. Plain values only. A 5xx does not send them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        params: Vec<Assignment>,
        /// 429 and 503: seconds written in the `Retry-After` header.
        #[serde(default)]
        retry_after: Option<Expr>,
        /// An event that outlives the refusal (an audit trail): same shape as a `publish` step. It is committed before the
        /// answer, alone: what the flow wrote or published earlier is undone all the same.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        publish: Option<FailPublish>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Ends an HTTP route early with an error status unless `claims` (a list of strings, typically the
    /// `permissions` claim of a verified token) contains `permission`. Replaces the raw `if !claims.contains(..)`
    /// conditions every protected route repeats.
    #[serde(rename_all = "camelCase")]
    RequirePermission {
        id: String,
        /// A list of strings: `claims.permissions`.
        claims: Expr,
        /// The permission that must be in the list, e.g. `crm.manage`.
        permission: String,
        #[serde(default = "default_forbidden_status")]
        status: u16,
        #[serde(default = "default_forbidden_message")]
        message: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Runs `steps` once per element of a list: a repeated field, a `Vec` variable, the rows of a `many` SQL step.
    /// `item` is the element, visible inside only (a scalar, or a schema whose fields are read with `item.field`);
    /// the variables of the enclosing flow stay visible, the ones bound inside do not leak out. The steps share the
    /// transaction of the handler: a `fail` or an error inside ends the whole request and rolls everything back.
    /// A `respond` is not allowed inside a loop (it would answer once per element).
    #[serde(rename_all = "camelCase")]
    ForEach {
        id: String,
        /// Name of the variable holding the current element.
        item: String,
        /// The list: an expression whose value is repeated.
        list: Expr,
        #[serde(default)]
        steps: Vec<Step>,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
    /// Plays the steps of a fragment of the service, in place. The variables they bind stay visible after it. A fragment
    /// can include another one (not itself, directly or not).
    #[serde(rename_all = "camelCase")]
    Include { id: String, fragment: String },
    /// Escape hatch: raw Rust statements inserted verbatim.
    #[serde(rename_all = "camelCase")]
    Code {
        id: String,
        code: String,
        /// Measure each run of the step (how many, how long, whether the flow went on) under this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metric: Option<String>,
    },
}

/// What a route answers when a step that expects one row finds none: a token that is unknown, expired or
/// already used, an account that does not exist. The message is fixed text or quotes `params`, like the one of `Fail`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SqlMissing {
    pub status: u16,
    pub message: String,
    /// A stable machine code, like the one of `Fail`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The values the answer carries, like the ones of `Fail`. They read what the flow knows before this step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Assignment>,
}

/// What a route answers when a write would break a constraint of the database. The message is fixed text or quotes
/// `params`, like the one of `Fail`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SqlOnConflict {
    /// The name of a unique constraint, a unique index or a foreign key of the table, or `<table>_pkey` for its primary key.
    /// An update or a delete may also name the foreign key of another table that points at this one.
    pub constraint: String,
    #[serde(default = "conflict_status")]
    pub status: u16,
    pub message: String,
    /// A stable machine code, like the one of `Fail`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The values the answer carries, like the ones of `Fail`. They read what the flow knows before this step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Assignment>,
}

fn conflict_status() -> u16 {
    409
}

/// A constraint a write can break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlConstraint {
    pub name: String,
    /// A foreign key; otherwise the row must be unique.
    pub reference: bool,
    /// The columns of the written table it holds on.
    pub columns: Vec<String>,
}

/// The answer to a valid token of another issuer (see `VerifyJwt.other_issuer`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OtherIssuer {
    pub issuer: String,
    pub status: u16,
    pub message: String,
    /// A stable machine code (`MDP_CHANGEMENT_REQUIS`): the body is `{ "code", "message", "error" }`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// Where the public keys that check a token come from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum JwksSource {
    /// The seeds of this service, in the environment: it checks what it signs.
    #[serde(rename_all = "camelCase")]
    Keys { key_envs: Vec<String> },
    /// The environment variable that holds the URL (`http://host:port/path`) of the JWKS of the service that signs. It is
    /// fetched once, and again when a token names a key that is not in it (a rotation), never more than every 10 seconds.
    #[serde(rename_all = "camelCase")]
    Url { url_env: String },
    /// A topic a service of the project publishes its JWKS on (its `jwksPublish`): the keys are read from the topic when the
    /// service starts and kept in memory, then kept up to date as they are published again. No call is made to check a
    /// token. While no key has arrived yet (the first seconds of a start), a token is answered a `503` with a `Retry-After`.
    #[serde(rename_all = "camelCase")]
    Topic { topic: String },
}

/// A header of a route response, whose value comes from the flow. Cookies have their own list, and the headers the
/// runtime sets itself (`Content-Type`, `Retry-After`, CORS...) are refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ResponseHeader {
    pub name: String,
    /// Text: a field, a literal or a value of the flow. A value that is not a valid header value is a 500, logged.
    pub value: Expr,
}

/// Names a response header cannot take: the runtime sets them, or they are the business of the connection.
pub const RESERVED_RESPONSE_HEADERS: &[&str] = &[
    "set-cookie",
    "content-type",
    "content-length",
    "content-encoding",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "upgrade",
    "te",
    "trailer",
    "host",
    "date",
    "retry-after",
    "vary",
];

/// A `Set-Cookie` of a route response. Safe by default: `HttpOnly`, `Secure`, `SameSite=Lax`, `Path=/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    pub name: String,
    pub value: Expr,
    /// Seconds before it expires; `0` deletes it. Absent: a session cookie.
    #[serde(default)]
    pub max_age_secs: Option<u32>,
    #[serde(default = "default_true")]
    pub http_only: bool,
    #[serde(default = "default_true")]
    pub secure: bool,
    #[serde(default)]
    pub same_site: SameSite,
    #[serde(default)]
    pub path: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SameSite {
    #[default]
    Lax,
    Strict,
    /// Sent cross-site: browsers then require `Secure`.
    None,
}

impl Cookie {
    pub fn new(name: impl Into<String>, value: Expr) -> Self {
        Self {
            name: name.into(),
            value,
            max_age_secs: None,
            http_only: true,
            secure: true,
            same_site: SameSite::Lax,
            path: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SqlOp {
    Select,
    Insert,
    Upsert,
    Update,
    Delete,
    // The number of rows that match (an int64 in `bind`), joins and conditions as in a select. No row is read.
    // (A plain comment: a doc comment would turn the schema of the whole enum into a `oneOf` the forms cannot read.)
    Count,
    // Numbers computed over the rows that match (`measures`: count, sum, min, max, avg), as one row, or as one row per
    // group (`groupBy`). Joins and conditions as in a select. Converted `into` a schema, or bound as a dictionary.
    Aggregate,
}

/// A value the database computes from the columns of a query: arithmetic, comparisons, a choice between cases. Typed by
/// the editor like everything else (a number is not compared with a text), and never raw SQL.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SqlExpr {
    /// A column of the table, or `table.column` for a joined one.
    Column {
        column: String,
    },
    /// A value of the flow (a path, a literal, an operation), or `now` for the database clock.
    Value {
        value: Expr,
    },
    /// `left <op> right` on two numbers. A whole division truncates; a division by zero fails the request.
    Arith {
        op: SqlArith,
        left: Box<SqlExpr>,
        right: Box<SqlExpr>,
    },
    /// `left <op> right`: a boolean. Both sides are of one kind (numbers, texts, timestamps, booleans).
    Compare {
        op: CmpOp,
        left: Box<SqlExpr>,
        right: Box<SqlExpr>,
    },
    /// Every one holds.
    And {
        all: Vec<SqlExpr>,
    },
    /// At least one holds.
    Or {
        any: Vec<SqlExpr>,
    },
    Not {
        expr: Box<SqlExpr>,
    },
    /// Whether the value is null.
    IsNull {
        expr: Box<SqlExpr>,
    },
    /// The value of the first case whose condition holds, `otherwise` when none does (`CASE WHEN ... THEN ... ELSE ... END`).
    Case {
        cases: Vec<SqlCase>,
        otherwise: Box<SqlExpr>,
    },
    /// The first value that is not null.
    Coalesce {
        args: Vec<SqlExpr>,
    },
    /// The day, week (its Monday) or month (its first day) a timestamp falls in, as a date (`2026-11-14`), seen from a
    /// time zone of the IANA database (`Europe/Paris`): the key of a `groupBy` per day.
    #[serde(rename_all = "camelCase")]
    Bucket {
        expr: Box<SqlExpr>,
        unit: SqlBucket,
        time_zone: String,
    },
}

/// One case of [`SqlExpr::Case`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SqlCase {
    /// A boolean.
    pub when: SqlExpr,
    pub then: SqlExpr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SqlArith {
    Add,
    Sub,
    Mul,
    Div,
}

impl SqlArith {
    pub fn sql(self) -> &'static str {
        match self {
            SqlArith::Add => "+",
            SqlArith::Sub => "-",
            SqlArith::Mul => "*",
            SqlArith::Div => "/",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SqlBucket {
    Day,
    Week,
    Month,
}

impl SqlBucket {
    pub fn sql(self) -> &'static str {
        match self {
            SqlBucket::Day => "day",
            SqlBucket::Week => "week",
            SqlBucket::Month => "month",
        }
    }
}

/// A field of the row that the database computes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SqlComputed {
    /// The field of the schema it fills; nested with dots (`stock.available`).
    pub field: String,
    pub expr: SqlExpr,
}

// What an aggregate computes. `count` counts the rows; `countDistinct` counts the different values of `expr` (null is
// not one; an int64, 0 when there is no row); `sum` adds a number (0 when there is no row: an int64 for whole
// numbers, a double otherwise); `min` and `max` keep the type of the value and `avg` is a double, all three null when
// there is no row (an optional field).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SqlAggFunc {
    Count,
    CountDistinct,
    Sum,
    Min,
    Max,
    Avg,
}

impl SqlAggFunc {
    /// The name of the SQL function (`countDistinct` is `count(DISTINCT ..)`: its own name, for the messages).
    pub fn sql(self) -> &'static str {
        match self {
            SqlAggFunc::Count => "count",
            SqlAggFunc::CountDistinct => "countDistinct",
            SqlAggFunc::Sum => "sum",
            SqlAggFunc::Min => "min",
            SqlAggFunc::Max => "max",
            SqlAggFunc::Avg => "avg",
        }
    }
}

/// A number computed over the rows of an `aggregate` step (or over each group of them).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SqlMeasure {
    /// The field of the schema it fills.
    pub field: String,
    pub func: SqlAggFunc,
    /// What is summed, compared or averaged: required for everything but `count`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr: Option<SqlExpr>,
    /// Only the rows for which this boolean holds are taken (`count(*) FILTER (WHERE ...)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<SqlExpr>,
}

/// For each row of a select, a number computed over the rows of another table of the service that point to it: how many
/// lines an order has, how many are received, the sum of their amounts. One query, whatever the number of rows. The rule
/// of the table (tenant, soft delete) applies to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SqlAggregate {
    /// The field of the schema it fills; nested with dots (`totals.line_count`).
    pub field: String,
    pub func: SqlAggFunc,
    /// The table whose rows are counted: one that is not already in the query.
    pub table: String,
    /// How its rows point to the row: `column` is a column of the query, `refColumn` one of `table`.
    pub on: Vec<SqlJoinOn>,
    /// What is summed, compared or averaged, over the columns of `table`: required for everything but `count`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr: Option<SqlExpr>,
    /// Conditions on the columns of `table`, all together.
    #[serde(default, rename = "where", skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<SqlCondition>,
    /// Only the rows of `table` for which this boolean holds (`received_qty >= ordered_qty`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<SqlExpr>,
}

/// For each row of a select, the rows of another table of the service that point to it, as a list in a repeated field of
/// the schema. The rows of the whole page are read in one query (`WHERE key = ANY(...)`, `WHERE key = $1` under a
/// select of one row), then handed to their row. A child reads like a select: columns, joins, nested fields, computed fields, aggregates and children of its own. The
/// rule of each table (tenant, soft delete) applies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SqlChild {
    /// The repeated field of the schema it fills; its type is the schema the child rows are converted into.
    pub field: String,
    pub table: String,
    /// How the rows point to their parent, one pair: `column` is a column of the parent query, `refColumn` one of `table`.
    pub on: Vec<SqlJoinOn>,
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub column_as: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joins: Vec<SqlJoin>,
    #[serde(default, rename = "where", skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<SqlCondition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_by: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub descending: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub then_by: Vec<SqlSort>,
    /// At most this many rows for each parent, the first ones in the order of `orderBy`, which it needs. Left out, all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub computed: Vec<SqlComputed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aggregates: Vec<SqlAggregate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SqlChild>,
}

/// `column <op> value`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SqlCondition {
    /// A column of the table, or `table.column` for a joined one.
    pub column: String,
    #[serde(default = "default_cmp")]
    pub op: CmpOp,
    #[serde(default = "default_null")]
    pub value: Expr,
    /// What is tested: a comparison with `op` (the default), membership in a list, a text that contains or starts with the
    /// value, or null. The last two ignore `value`.
    #[serde(default, skip_serializing_if = "SqlTest::is_compare")]
    pub test: SqlTest,
    /// `contains` and `startsWith` on a text column: accents do not count either (`equerre` finds `Équerre`, `oeillet`
    /// finds `œillet`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_accents: bool,
    /// A filter the request may leave out: without a value (absent, an empty text, an empty list) the condition keeps every
    /// row, its alternatives included. Not on an update or a delete, nor on an alternative.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// Alternatives: the condition holds when it does, or when any of these does (`(a OR b OR c)`). Each alternative may
    /// have its own. The conditions of the `where` stay AND-ed together.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub or: Vec<SqlCondition>,
}

fn default_cmp() -> CmpOp {
    CmpOp::Eq
}

fn default_null() -> Expr {
    Expr::Literal { value: Value::Null }
}

/// What a `where` condition tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SqlTest {
    /// `column <op> value`.
    #[default]
    Compare,
    /// The column is one of a list of values (`= ANY(list)`).
    In,
    /// A column contains the value, ignoring case: a text, or a uuid or a whole number as it is written. `%` and `_` in the
    /// value are plain characters.
    Contains,
    /// A column starts with the value, as `contains` reads it.
    StartsWith,
    /// The column is null.
    IsNull,
    /// The column is not null.
    IsNotNull,
}

impl SqlTest {
    pub fn is_compare(&self) -> bool {
        *self == SqlTest::Compare
    }

    /// Whether the condition reads a value.
    pub fn has_value(self) -> bool {
        !matches!(self, SqlTest::IsNull | SqlTest::IsNotNull)
    }

    /// Whether it searches a text.
    pub fn is_search(self) -> bool {
        matches!(self, SqlTest::Contains | SqlTest::StartsWith)
    }
}

/// The lock a select takes on the rows it reads, held until the transaction commits. `share` is `FOR SHARE`: nobody
/// changes or deletes the rows, others may lock them the same way. `update` is `FOR NO KEY UPDATE`: the rows are about
/// to be written, one transaction at a time, while inserts that reference them still pass.
// No comment on the variants: the schema would no longer be a plain list of words, and the editor a list to pick from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SqlLock {
    Share,
    Update,
}

/// How a joined table is matched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SqlJoinKind {
    /// Only the rows that have a match.
    #[default]
    Inner,
    /// Every row of what comes before, with null columns when nothing matches.
    Left,
}

/// A table joined to the one of the step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SqlJoin {
    #[serde(default)]
    pub kind: SqlJoinKind,
    /// A table of the service, not already in the query.
    pub table: String,
    /// The prefix of the fields this table's columns give in the row (`alias_column`); the table name when absent. A
    /// rename of the table sets it, so that the schemas the rows are converted into keep their field names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// The pairs of columns that match, all together (`ON a = b AND c = d`). A foreign key declared on one of the two
    /// tables gives them.
    pub on: Vec<SqlJoinOn>,
}

/// `column = joined.refColumn`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SqlJoinOn {
    /// A column of a table that comes before: `column` for the table of the step, `table.column` for another.
    pub column: String,
    /// A column of the joined table.
    pub ref_column: String,
}

/// A sort key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SqlSort {
    /// A column of the table, or `table.column` for a joined one.
    pub column: String,
    #[serde(default)]
    pub descending: bool,
}

/// The first sort key of a select, picked by the request among those the author lists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SqlOrderFrom {
    /// The name of the sort (a text of the flow). Absent or empty: the `orderBy` of the step. A name that is not one of
    /// `choices` is refused with a 400.
    pub key: Expr,
    /// What each name sorts on: a column (`table.column` for a joined one), or the `field` of a computed field or of an
    /// aggregate per row. An index on the column serves the sort.
    pub choices: std::collections::BTreeMap<String, String>,
    /// Whether the sort goes down (a bool of the flow), whichever key it is. Left out or absent: `descending` of the step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descending: Option<Expr>,
}

/// One column a select reads, resolved against the tables of the step.
#[derive(Debug, Clone)]
pub struct SqlOutColumn<'a> {
    /// The name of the field of the row: the column name, or `table_column` for a joined table.
    pub field: String,
    pub table: &'a Table,
    pub column: &'a Column,
    /// Null is possible: the column says so, or its table is joined with a left join.
    pub optional: bool,
}

impl Service {
    /// The table and column a name of an SQL step stands for: `column` is the table of the step, `table.column` one of
    /// the tables joined to it. The bool says whether the table is the right side of a left join.
    pub fn sql_column<'a>(
        &'a self,
        base: &str,
        joins: &[SqlJoin],
        name: &str,
    ) -> Option<(&'a Table, &'a Column, bool)> {
        let (table, column) = match name.split_once('.') {
            Some((t, c)) => (t, c),
            None => (base, name),
        };
        if table != base && !joins.iter().any(|j| j.table == table) {
            return None;
        }
        let left = table != base
            && joins
                .iter()
                .any(|j| j.table == table && j.kind == SqlJoinKind::Left);
        let t = self.table(table)?;
        Some((t, t.column(column)?, left))
    }

    /// The columns a select reads, in order, with the name of their field. The ones that do not exist are left out (the
    /// validator reports them).
    pub fn sql_out_columns<'a>(
        &'a self,
        base: &str,
        joins: &[SqlJoin],
        columns: &[String],
        column_as: &std::collections::BTreeMap<String, String>,
    ) -> Vec<SqlOutColumn<'a>> {
        columns
            .iter()
            .filter_map(|n| {
                let (table, column, left) = self.sql_column(base, joins, n)?;
                let prefix = joins
                    .iter()
                    .find(|j| j.table == table.name)
                    .map(|j| j.alias.as_deref().unwrap_or(&j.table));
                Some(SqlOutColumn {
                    field: match (column_as.get(n), prefix.filter(|_| table.name != base)) {
                        (Some(a), _) => a.clone(),
                        (None, None) => column.name.clone(),
                        (None, Some(prefix)) => format!("{prefix}_{}", column.name),
                    },
                    table,
                    column,
                    optional: column.nullable || left,
                })
            })
            .collect()
    }
}

impl SqlCondition {
    pub fn new(column: impl Into<String>, op: CmpOp, value: Expr) -> Self {
        Self {
            column: column.into(),
            op,
            value,
            test: SqlTest::Compare,
            ignore_accents: false,
            optional: false,
            or: Vec::new(),
        }
    }

    /// This condition and every alternative under it, depth first.
    pub fn all(&self) -> Vec<&SqlCondition> {
        let mut out = vec![self];
        for alt in &self.or {
            out.extend(alt.all());
        }
        out
    }

    pub fn sql_op(&self) -> &'static str {
        match self.op {
            CmpOp::Eq => "=",
            CmpOp::Ne => "<>",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
        }
    }
}

impl HttpMethod {
    /// A method that can be sent twice with the same effect (RFC 9110): an outbound call may be retried safely.
    pub fn is_idempotent(self) -> bool {
        !matches!(self, HttpMethod::Post | HttpMethod::Patch)
    }
}

/// How an outbound call authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum HttpAuthKind {
    /// `Authorization: Bearer <token>`.
    Bearer,
    /// `Authorization: Basic` with a user name and a password.
    Basic,
    /// A key in a header of your choice.
    ApiKey,
}

/// How the body of an outbound call is encoded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum HttpBodyFormat {
    /// A JSON object (numbers and booleans stay what they are).
    Json,
    /// `application/x-www-form-urlencoded`, as Stripe and Twilio take it.
    #[default]
    Form,
}

/// What an outbound call that did not succeed (not a 2xx, no answer in time, host unreachable) does to the flow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum HttpOnError {
    /// The flow stops and the transaction is rolled back: the route answers `error_status`.
    #[default]
    Fail,
    /// The flow goes on and reads the status (`status_bind`, `0` when nobody answered) to decide, with a branch.
    Continue,
}

fn default_http_timeout_secs() -> u32 {
    10
}

fn default_http_error_status() -> u16 {
    502
}

fn default_forbidden_status() -> u16 {
    403
}

fn default_forbidden_message() -> String {
    "Forbidden".into()
}

fn default_http_error_message() -> String {
    "the external service did not answer correctly".into()
}

impl Step {
    /// The limit of a step whose work is heavy, as `(maxConcurrent, concurrencyGroup)`: `None` for a step that cannot
    /// have one.
    pub fn work_limit(&self) -> Option<(Option<u32>, Option<&str>)> {
        match self {
            Step::HashPassword {
                max_concurrent,
                concurrency_group,
                ..
            }
            | Step::VerifyPassword {
                max_concurrent,
                concurrency_group,
                ..
            }
            | Step::PasswordStrength {
                max_concurrent,
                concurrency_group,
                ..
            }
            | Step::PdfDocument {
                max_concurrent,
                concurrency_group,
                ..
            }
            | Step::ObjectPut {
                max_concurrent,
                concurrency_group,
                ..
            }
            | Step::ObjectGet {
                max_concurrent,
                concurrency_group,
                ..
            }
            | Step::XlsxRead {
                max_concurrent,
                concurrency_group,
                ..
            } => Some((*max_concurrent, concurrency_group.as_deref())),
            _ => None,
        }
    }

    /// The event a step publishes besides `Publish`: the audit event of an `onFail`, or of a `fail`.
    pub fn fail_publish(&self) -> Option<&FailPublish> {
        match self {
            Step::VerifyPassword { on_fail, .. }
            | Step::TotpVerify { on_fail, .. }
            | Step::RecoveryCodeUse { on_fail, .. }
            | Step::PasskeyLoginFinish { on_fail, .. } => {
                on_fail.as_ref().and_then(|o| o.publish.as_ref())
            }
            Step::Fail { publish, .. } => publish.as_ref(),
            Step::RefreshRotate { on_replay, .. } => {
                on_replay.as_ref().and_then(|o| o.publish.as_ref())
            }
            _ => None,
        }
    }

    /// The PDF document a step starts (`pdfDocument`) or works on, for the PDF steps.
    pub fn pdf_doc(&self) -> Option<&str> {
        match self {
            Step::PdfDocument { bind: doc, .. }
            | Step::PdfText { doc, .. }
            | Step::PdfColumns { doc, .. }
            | Step::PdfTable { doc, .. }
            | Step::PdfFields { doc, .. }
            | Step::PdfImage { doc, .. }
            | Step::PdfSeparator { doc, .. }
            | Step::PdfRender { doc, .. } => Some(doc),
            _ => None,
        }
    }

    /// The name the runs of the step are measured under, when they are.
    pub fn metric(&self) -> Option<&str> {
        match self {
            Step::Log { metric, .. }
            | Step::Let { metric, .. }
            | Step::Assign { metric, .. }
            | Step::Append { metric, .. }
            | Step::Publish { metric, .. }
            | Step::PublishLive { metric, .. }
            | Step::LiveGrants { metric, .. }
            | Step::SessionTrace { metric, .. }
            | Step::SessionRevoke { metric, .. }
            | Step::CallRpc { metric, .. }
            | Step::Branch { metric, .. }
            | Step::Respond { metric, .. }
            | Step::RateLimit { metric, .. }
            | Step::Flag { metric, .. }
            | Step::Audit { metric, .. }
            | Step::AuditRead { metric, .. }
            | Step::NextNumber { metric, .. }
            | Step::Meter { metric, .. }
            | Step::CheckQuota { metric, .. }
            | Step::Sql { metric, .. }
            | Step::HashPassword { metric, .. }
            | Step::VerifyPassword { metric, .. }
            | Step::ApiKeyCreate { metric, .. }
            | Step::ApiKeyVerify { metric, .. }
            | Step::ApiKeyRevoke { metric, .. }
            | Step::RefreshRotate { metric, .. }
            | Step::RefreshRevoke { metric, .. }
            | Step::CacheGet { metric, .. }
            | Step::CacheSet { metric, .. }
            | Step::CacheUpdate { metric, .. }
            | Step::SearchPut { metric, .. }
            | Step::SearchDelete { metric, .. }
            | Step::SearchQuery { metric, .. }
            | Step::PasswordStrength { metric, .. }
            | Step::Sha256 { metric, .. }
            | Step::SignJwt { metric, .. }
            | Step::VerifyJwt { metric, .. }
            | Step::Jwks { metric, .. }
            | Step::Encrypt { metric, .. }
            | Step::Decrypt { metric, .. }
            | Step::TotpGenerate { metric, .. }
            | Step::TotpVerify { metric, .. }
            | Step::RecoveryCodes { metric, .. }
            | Step::RecoveryCodeUse { metric, .. }
            | Step::PasskeyRegisterStart { metric, .. }
            | Step::PasskeyRegisterFinish { metric, .. }
            | Step::PasskeyLoginStart { metric, .. }
            | Step::PasskeyLoginFinish { metric, .. }
            | Step::ImageSniff { metric, .. }
            | Step::XlsxRead { metric, .. }
            | Step::ObjectPut { metric, .. }
            | Step::ObjectGet { metric, .. }
            | Step::ObjectDelete { metric, .. }
            | Step::ObjectPresignGet { metric, .. }
            | Step::ObjectPresignPut { metric, .. }
            | Step::PdfDocument { metric, .. }
            | Step::PdfText { metric, .. }
            | Step::PdfColumns { metric, .. }
            | Step::PdfTable { metric, .. }
            | Step::PdfFields { metric, .. }
            | Step::PdfImage { metric, .. }
            | Step::PdfSeparator { metric, .. }
            | Step::PdfRender { metric, .. }
            | Step::VerifyHmac { metric, .. }
            | Step::HttpCall { metric, .. }
            | Step::Fail { metric, .. }
            | Step::RequirePermission { metric, .. }
            | Step::ForEach { metric, .. }
            | Step::VerifyChallenge { metric, .. }
            | Step::CacheDelete { metric, .. }
            | Step::RandomToken { metric, .. }
            | Step::Code { metric, .. } => metric.as_deref().filter(|m| !m.is_empty()),
            Step::Include { .. } => None,
        }
    }

    /// The same step, measured under `name` or not at all.
    pub fn set_metric(&mut self, name: Option<String>) {
        match self {
            Step::Log { metric, .. }
            | Step::Let { metric, .. }
            | Step::Assign { metric, .. }
            | Step::Append { metric, .. }
            | Step::Publish { metric, .. }
            | Step::PublishLive { metric, .. }
            | Step::LiveGrants { metric, .. }
            | Step::SessionTrace { metric, .. }
            | Step::SessionRevoke { metric, .. }
            | Step::CallRpc { metric, .. }
            | Step::Branch { metric, .. }
            | Step::Respond { metric, .. }
            | Step::RateLimit { metric, .. }
            | Step::Flag { metric, .. }
            | Step::Audit { metric, .. }
            | Step::AuditRead { metric, .. }
            | Step::NextNumber { metric, .. }
            | Step::Meter { metric, .. }
            | Step::CheckQuota { metric, .. }
            | Step::Sql { metric, .. }
            | Step::HashPassword { metric, .. }
            | Step::VerifyPassword { metric, .. }
            | Step::ApiKeyCreate { metric, .. }
            | Step::ApiKeyVerify { metric, .. }
            | Step::ApiKeyRevoke { metric, .. }
            | Step::RefreshRotate { metric, .. }
            | Step::RefreshRevoke { metric, .. }
            | Step::CacheGet { metric, .. }
            | Step::CacheSet { metric, .. }
            | Step::CacheUpdate { metric, .. }
            | Step::SearchPut { metric, .. }
            | Step::SearchDelete { metric, .. }
            | Step::SearchQuery { metric, .. }
            | Step::PasswordStrength { metric, .. }
            | Step::Sha256 { metric, .. }
            | Step::SignJwt { metric, .. }
            | Step::VerifyJwt { metric, .. }
            | Step::Jwks { metric, .. }
            | Step::Encrypt { metric, .. }
            | Step::Decrypt { metric, .. }
            | Step::TotpGenerate { metric, .. }
            | Step::TotpVerify { metric, .. }
            | Step::RecoveryCodes { metric, .. }
            | Step::RecoveryCodeUse { metric, .. }
            | Step::PasskeyRegisterStart { metric, .. }
            | Step::PasskeyRegisterFinish { metric, .. }
            | Step::PasskeyLoginStart { metric, .. }
            | Step::PasskeyLoginFinish { metric, .. }
            | Step::ImageSniff { metric, .. }
            | Step::XlsxRead { metric, .. }
            | Step::ObjectPut { metric, .. }
            | Step::ObjectGet { metric, .. }
            | Step::ObjectDelete { metric, .. }
            | Step::ObjectPresignGet { metric, .. }
            | Step::ObjectPresignPut { metric, .. }
            | Step::PdfDocument { metric, .. }
            | Step::PdfText { metric, .. }
            | Step::PdfColumns { metric, .. }
            | Step::PdfTable { metric, .. }
            | Step::PdfFields { metric, .. }
            | Step::PdfImage { metric, .. }
            | Step::PdfSeparator { metric, .. }
            | Step::PdfRender { metric, .. }
            | Step::VerifyHmac { metric, .. }
            | Step::HttpCall { metric, .. }
            | Step::Fail { metric, .. }
            | Step::RequirePermission { metric, .. }
            | Step::ForEach { metric, .. }
            | Step::VerifyChallenge { metric, .. }
            | Step::CacheDelete { metric, .. }
            | Step::RandomToken { metric, .. }
            | Step::Code { metric, .. } => *metric = name,
            Step::Include { .. } => {}
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Step::Log { id, .. }
            | Step::Let { id, .. }
            | Step::Assign { id, .. }
            | Step::Append { id, .. }
            | Step::Publish { id, .. }
            | Step::PublishLive { id, .. }
            | Step::LiveGrants { id, .. }
            | Step::SessionTrace { id, .. }
            | Step::SessionRevoke { id, .. }
            | Step::CallRpc { id, .. }
            | Step::Branch { id, .. }
            | Step::Respond { id, .. }
            | Step::Sql { id, .. }
            | Step::Fail { id, .. }
            | Step::RequirePermission { id, .. }
            | Step::RateLimit { id, .. }
            | Step::NextNumber { id, .. }
            | Step::Flag { id, .. }
            | Step::Audit { id, .. }
            | Step::AuditRead { id, .. }
            | Step::Meter { id, .. }
            | Step::CheckQuota { id, .. }
            | Step::VerifyChallenge { id, .. }
            | Step::VerifyHmac { id, .. }
            | Step::HttpCall { id, .. }
            | Step::Encrypt { id, .. }
            | Step::SignJwt { id, .. }
            | Step::VerifyJwt { id, .. }
            | Step::Jwks { id, .. }
            | Step::TotpGenerate { id, .. }
            | Step::TotpVerify { id, .. }
            | Step::RecoveryCodes { id, .. }
            | Step::RecoveryCodeUse { id, .. }
            | Step::PasskeyRegisterStart { id, .. }
            | Step::PasskeyRegisterFinish { id, .. }
            | Step::PasskeyLoginStart { id, .. }
            | Step::PasskeyLoginFinish { id, .. }
            | Step::ImageSniff { id, .. }
            | Step::XlsxRead { id, .. }
            | Step::ObjectPut { id, .. }
            | Step::ObjectGet { id, .. }
            | Step::ObjectDelete { id, .. }
            | Step::ObjectPresignGet { id, .. }
            | Step::ObjectPresignPut { id, .. }
            | Step::Decrypt { id, .. }
            | Step::HashPassword { id, .. }
            | Step::VerifyPassword { id, .. }
            | Step::RandomToken { id, .. }
            | Step::PasswordStrength { id, .. }
            | Step::ApiKeyCreate { id, .. }
            | Step::ApiKeyVerify { id, .. }
            | Step::ApiKeyRevoke { id, .. }
            | Step::RefreshRotate { id, .. }
            | Step::RefreshRevoke { id, .. }
            | Step::CacheGet { id, .. }
            | Step::CacheSet { id, .. }
            | Step::CacheUpdate { id, .. }
            | Step::CacheDelete { id, .. }
            | Step::SearchPut { id, .. }
            | Step::SearchDelete { id, .. }
            | Step::SearchQuery { id, .. }
            | Step::Sha256 { id, .. }
            | Step::PdfDocument { id, .. }
            | Step::PdfText { id, .. }
            | Step::PdfColumns { id, .. }
            | Step::PdfTable { id, .. }
            | Step::PdfFields { id, .. }
            | Step::PdfImage { id, .. }
            | Step::PdfSeparator { id, .. }
            | Step::PdfRender { id, .. }
            | Step::ForEach { id, .. }
            | Step::Include { id, .. }
            | Step::Code { id, .. } => id,
        }
    }

    /// Whether one of the refusals this step writes itself carries values (`params`).
    pub fn tells_params(&self) -> bool {
        match self {
            Step::Fail { params, .. } => !params.is_empty(),
            Step::Sql {
                missing,
                on_conflict,
                ..
            } => {
                missing.iter().any(|m| !m.params.is_empty())
                    || on_conflict.iter().any(|a| !a.params.is_empty())
            }
            _ => false,
        }
    }

    /// Visits this step and every nested step, depth first.
    pub fn walk<'a>(&'a self, f: &mut impl FnMut(&'a Step)) {
        f(self);
        if let Step::Branch {
            then, otherwise, ..
        } = self
        {
            for s in then.iter().chain(otherwise) {
                s.walk(f);
            }
        }
        if let Step::ForEach { steps, .. } = self {
            for s in steps {
                s.walk(f);
            }
        }
    }
}

/// A circuit breaker on a dependency (an external service, another service of the project), in the manner of Resilience4j.
/// **Closed**: the calls go through and their failures are counted. When `failures` of them happen within `windowSecs` (a sliding
/// window), the circuit **opens**: for `openSecs` every call is refused at once, without being made (a service that is down is not
/// asked, so it is not hammered while it recovers, and the caller does not wait for a timeout). Then it is **half-open**: one
/// call is let through to try; if it succeeds the circuit closes, if it fails it opens again for another `openSecs`. A failure is
/// what means the dependency is unwell: a timeout, no answer, a 429, a 5xx (or, for gRPC, `unavailable`, `deadline exceeded`,
/// `internal`, `unknown`, `resource exhausted`); a 4xx is the caller's fault and counts for nothing. The state is kept in the
/// memory of each instance, and shared by every step that calls the same dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CircuitConfig {
    /// How many failures within the window open the circuit.
    #[serde(default = "default_circuit_failures")]
    pub failures: u32,
    /// The sliding window the failures are counted in, in seconds.
    #[serde(default = "default_circuit_window")]
    pub window_secs: u32,
    /// How long the circuit stays open before it lets one call try, in seconds.
    #[serde(default = "default_circuit_open")]
    pub open_secs: u32,
}

/// A cache entry lives less than this (`cacheSet`, `ttlMs`): a month of 30 days, in milliseconds. Beyond, a stale object
/// would outlive any reasonable change of the data it copies.
pub const CACHE_TTL_MAX_MS: u64 = 30 * 24 * 60 * 60 * 1000;

pub const DEFAULT_CIRCUIT_FAILURES: u32 = 5;
pub const DEFAULT_CIRCUIT_WINDOW_SECS: u32 = 30;
pub const DEFAULT_CIRCUIT_OPEN_SECS: u32 = 30;

fn default_circuit_failures() -> u32 {
    DEFAULT_CIRCUIT_FAILURES
}
fn default_circuit_window() -> u32 {
    DEFAULT_CIRCUIT_WINDOW_SECS
}
fn default_circuit_open() -> u32 {
    DEFAULT_CIRCUIT_OPEN_SECS
}

impl Default for CircuitConfig {
    fn default() -> Self {
        Self {
            failures: DEFAULT_CIRCUIT_FAILURES,
            window_secs: DEFAULT_CIRCUIT_WINDOW_SECS,
            open_secs: DEFAULT_CIRCUIT_OPEN_SECS,
        }
    }
}

/// The share of subjects a flag is on for when nothing says otherwise: all of them (when it is enabled).
pub const DEFAULT_FLAG_ROLLOUT: u8 = 100;

fn default_flag_rollout() -> u8 {
    DEFAULT_FLAG_ROLLOUT
}

/// Entries in a page of the audit journal, and the most.
pub const DEFAULT_AUDIT_PAGE: u32 = 50;
pub const MAX_AUDIT_PAGE: u32 = 200;

fn default_audit_page() -> u32 {
    DEFAULT_AUDIT_PAGE
}

/// The first number of a sequence.
pub const DEFAULT_SEQUENCE_START: i64 = 1;

fn default_sequence_start() -> i64 {
    DEFAULT_SEQUENCE_START
}

/// The score under which `passwordStrength` refuses a password: "safely unguessable".
pub const DEFAULT_MIN_PASSWORD_SCORE: u8 = 3;

/// A judgment of a clear password that refuses nothing: `bind` (a `bool`) is true when the score (zxcvbn, 0 to 4) is under
/// `below` (3 by default), so that the answer can ask the person to change it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Weakness {
    pub bind: String,
    #[serde(default = "default_min_score")]
    pub below: u8,
    /// Texts the password must not be made of: the e-mail address, the name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Expr>,
}

/// What a refusing check does on its way out: an event for the audit trail and/or its own answer. The event is queued in the
/// outbox and the transaction is **committed** before the refusal (a plain refusal rolls everything back, the event too), so
/// what the flow wrote earlier is kept: put the check first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnFail {
    /// The event published when the check refuses: same shape as a `publish` step (topic of the service, payload).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish: Option<FailPublish>,
    /// The answer, instead of the check's own (`401 invalid code`; `401 invalid credentials` for `verifyPassword`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fail: Option<FailAs>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FailPublish {
    pub topic: String,
    #[serde(default)]
    pub payload: Vec<Assignment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FailAs {
    pub status: u16,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

fn default_min_score() -> u8 {
    DEFAULT_MIN_PASSWORD_SCORE
}

/// What a quota adds the use up over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum UsagePeriod {
    Hour,
    Day,
    #[default]
    Month,
    Year,
    /// Everything since the first use: a stock (seats, storage) more than a flow.
    Forever,
}

impl UsagePeriod {
    /// The unit `date_trunc` cuts the calendar at; none for `forever`.
    pub fn unit(self) -> Option<&'static str> {
        match self {
            UsagePeriod::Hour => Some("hour"),
            UsagePeriod::Day => Some("day"),
            UsagePeriod::Month => Some("month"),
            UsagePeriod::Year => Some("year"),
            UsagePeriod::Forever => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Assignment {
    pub field: String,
    pub value: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Expr {
    /// A variable or a field of one: `input.order_id`.
    Path {
        path: String,
    },
    Literal {
        value: Value,
    },
    /// Rust expression, inserted verbatim and not type-checked by the editor.
    Raw {
        code: String,
    },
    /// The database clock (`now()`), for the timestamp columns of an SQL step: `expires_at > now()`.
    Now,
    /// A text with values in it: `Order {input.id} of {customer.name}`. Each `{path}` is a plain value (text, number,
    /// bool, uuid) written as text; `{{` and `}}` are literal braces.
    Template {
        template: String,
    },
    /// A typed operation on values (see [`Func`]): arithmetic, text, defaults. No Rust involved.
    Call {
        func: Func,
        args: Vec<Expr>,
    },
    /// A value of a schema, built field by field: `{ number, size, total_items }`. The fields left out take their default
    /// value. For a `let` of a schema, a field of a `respond`, an element to `append`, or a field of another object.
    Object {
        schema: String,
        #[serde(default)]
        fields: Vec<Assignment>,
    },
}

/// The typed operations of [`Expr::Call`]. The number of arguments and their types are fixed per operation (the
/// editor lists them); integer arithmetic is checked: an overflow or a division by zero fails the request with a
/// 500 instead of wrapping around silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Func {
    /// Joins any number (at least one) of texts.
    Concat,
    /// Lower case of a text.
    Lower,
    /// Upper case of a text.
    Upper,
    /// A text without the spaces around it.
    Trim,
    /// A user's HTML made safe to store and show again (or to put in a mail): the scripts, the styles, the frames, the event
    /// attributes (`onclick`) and the links that run code (`javascript:`) are removed, what is left is the formatting (`p`, `b`,
    /// `a`, lists, headings, tables, quotes, images...), and the links get `rel="noopener noreferrer"`. An allow-list (Ammonia),
    /// not a list of what is forbidden: a tag it does not know is dropped. A text, as text.
    SanitizeHtml,
    /// Number of characters of a text (int64).
    Length,
    /// Whether a text contains another one (bool).
    Contains,
    /// Whether a text starts with another one (bool).
    StartsWith,
    /// Whether a text ends with another one (bool).
    EndsWith,
    /// `replace(text, from, to)`: every occurrence of `from` replaced by `to`.
    Replace,
    /// `split(text, separator)`: the list of the pieces (a list of texts).
    Split,
    /// `join(list, separator)`: a list of texts as one text.
    Join,
    /// `a + b` on two numbers of the same type.
    Add,
    /// `a - b` on two numbers of the same type.
    Sub,
    /// `a * b` on two numbers of the same type.
    Mul,
    /// `a / b`, truncated for integers; a division by zero is a 500.
    Div,
    /// Remainder of `a / b` for integers; a division by zero is a 500.
    Rem,
    /// The smaller of two numbers of the same type.
    Min,
    /// The larger of two numbers of the same type.
    Max,
    /// A float rounded to the nearest integer (int64); halves go away from zero.
    Round,
    /// A float rounded down (int64).
    Floor,
    /// A float rounded up (int64).
    Ceil,
    /// A number as an int32; a value that does not fit is a 500.
    ToInt32,
    /// A number as an int64; a float is truncated, an out-of-range one is a 500.
    ToInt64,
    /// A number as a double.
    ToDouble,
    /// A plain value as text.
    ToText,
    /// A text as an int64: absent when it is not a number (an optional int64).
    ParseInt64,
    /// A text as a double: absent when it is not a number (an optional double).
    ParseDouble,
    /// `default(optional, fallback)`: the value when it is present, else the fallback.
    Default,
    /// A new random UUID (v4), as a uuid.
    NewUuid,
    /// A new UUID version 7, as a uuid: the first 48 bits are the time in milliseconds, so the identifiers **sort in the order
    /// they were made**. A primary key that is a v7 fills the index of its table from its end, not at random places: inserts stay
    /// fast on a large table, and a listing by identifier is a listing by date.
    NewUuidV7,
    /// `shortId(number)`: a whole number (an int64, zero or more) as a short text of letters and digits (`UkLWZg`, at least six
    /// characters), for an address a person reads or pastes: `/invoices/UkLWZg`. Sqids: the same number is always the same text,
    /// and `fromShortId` gives the number back. **It hides the order of the numbers from the eye, not from a person who wants to
    /// find it**: it is not a secret and protects nothing, access still has to be checked.
    ShortId,
    /// `fromShortId(text)`: the number a text made by `shortId` stands for, absent when the text is not one (anything else, even
    /// something that looks like one, is absent: only the exact text `shortId` makes is read).
    FromShortId,
    /// Number of elements of a list (int64).
    ListLength,
    /// The current instant, in whole seconds since 1970 (int64): what the functions below take and give.
    NowSeconds,
    /// `localDate(seconds, zone)`: the calendar day of an instant in a time zone, as `2026-03-29` (a text). A report "per day" is
    /// per day **of someone**: 23:30 in Paris is already the next day in Tokyo.
    LocalDate,
    /// `localTime(seconds, zone)`: an instant as the local date and time with the offset of the zone then, as
    /// `2026-03-29T03:30:00+02:00` (RFC 3339, a text).
    LocalTime,
    /// `formatDateTime(seconds, zone, language)`: an instant as a person reads it, the local date and the time to the minute
    /// written the way the language does: `formatDateTime(1798118760, "Europe/Paris", "fr")` is `24/12/2026 à 14:26`, `"en"`
    /// gives `12/24/2026, 2:26 PM`, `"en-GB"` `24/12/2026, 14:26`, `"de"` `24.12.2026, 14:26`. A language that is not known
    /// is written `2026-12-24 14:26`, which nobody reads as another day.
    FormatDateTime,
    /// `startOfDay(seconds, zone)`: the instant (seconds, int64) at which the day of `seconds` began in the zone. A day is not 86400
    /// seconds: it is 82800 the day the clocks go forward and 90000 the day they go back.
    StartOfDay,
    /// `addDays(seconds, days, zone)`: the instant `days` calendar days later (or earlier, if negative) **at the same time on the
    /// clock** in the zone: a day later at 09:00 is 09:00 the next day, 23 or 25 hours after across a change of time.
    AddDays,
    /// `addMonths(seconds, months, zone)`: the same on the clock `months` calendar months later; the 31st plus a month is the last
    /// day of the next month (`January 31` gives `February 28`).
    AddMonths,
    /// `parseLocal(text, zone)`: the instant (seconds, int64) of a date and time written without offset, `2026-03-29T10:00:00` or
    /// `2026-03-29 10:00` (a date alone is its midnight), read in the zone; absent when the text is not one. A time that does not
    /// exist (the hour skipped when the clocks go forward) is moved forward by the gap, one that happens twice is the first.
    ParseLocal,
    /// `pageCount(total, size)`: how many pages of `size` rows `total` rows make (int64, rounded up; 0 when `size` is
    /// not positive).
    PageCount,
    /// `formatNumber(number, decimals, language)`: a number as a person reads it, with `decimals` digits after the
    /// separator (0 to 6, rounded) and its thousands grouped the way the language does: `formatNumber(1234.5, 2, "fr")`
    /// is `1 234,50` (a no-break space, so the number is never cut), `"en"` gives `1,234.50`, `"de"` `1.234,50`.
    FormatNumber,
    /// `formatCents(cents, language)`: an amount kept as a whole number of cents (int64, the exact way to keep money),
    /// written with two decimals: `formatCents(123450, "fr")` is `1 234,50`. Nothing is rounded.
    FormatCents,
    /// `eq(a, b)`: whether two plain values of one type are equal, as a bool (to fill a bool field without a branch).
    Eq,
    /// `ne(a, b)`: whether they differ.
    Ne,
    /// `lt(a, b)`: whether a number or a text is before another.
    Lt,
    /// `lte(a, b)`: before or equal.
    Lte,
    /// `gt(a, b)`: after.
    Gt,
    /// `gte(a, b)`: after or equal.
    Gte,
    /// `and(a, b, ...)`: whether every bool is true.
    And,
    /// `or(a, b, ...)`: whether one bool at least is true.
    Or,
    /// `not(a)`: the other bool.
    Not,
    /// `at(list, index)`: the element of a list of plain values at this place, the first one being 0; absent when the list
    /// is shorter (or the index negative): `default(at(split(name, " "), 0), "")`.
    At,
    /// `padLeft(text, length, pad)`: the text with the first character of `pad` repeated before it until it is `length`
    /// characters long (never cut): `padLeft(toText(number), 4, "0")` is `0042`.
    PadLeft,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Condition {
    Compare {
        left: Expr,
        op: CmpOp,
        right: Expr,
    },
    /// Rust boolean expression.
    Raw {
        code: String,
    },
    /// True when every condition is (an empty list is true).
    And {
        conditions: Vec<Condition>,
    },
    /// True when one condition is (an empty list is false).
    Or {
        conditions: Vec<Condition>,
    },
    /// The opposite of a condition.
    Not {
        condition: Box<Condition>,
    },
    /// An optional value has a value (a path to an optional field or variable, or a call).
    Present {
        value: Expr,
    },
    /// An optional value is absent.
    Absent {
        value: Expr,
    },
    /// A text has no character, or a list no element.
    Empty {
        value: Expr,
    },
    /// The value equals one of these (all of the same plain type).
    In {
        value: Expr,
        values: Vec<Expr>,
    },
    /// A bool value: a `bool` variable or field, or an operation that answers yes or no (`contains`...).
    Test {
        value: Expr,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum CmpOp {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
}

impl CmpOp {
    pub fn rust(self) -> &'static str {
        match self {
            CmpOp::Eq => "==",
            CmpOp::Ne => "!=",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
        }
    }
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            name: name.into(),
            outbox: OutboxConfig::default(),
            messages: vec![],
            topics: vec![],
            services: vec![],
            pods: Default::default(),
            openapi: Default::default(),
            fragments: Vec::new(),
            metrics: Default::default(),
            validation: Default::default(),
            domains: Vec::new(),
        }
    }

    /// Whether the stack holds a key-value server (DragonflyDB): there is a real-time service, or a service counts its rate
    /// limits in it or keeps a cache there.
    pub fn uses_store(&self) -> bool {
        self.services
            .iter()
            .any(|s| s.kind == ServiceKind::Realtime || s.uses_key_value())
    }

    /// Whether the stack holds a search server (Meilisearch): a service has a search step.
    pub fn uses_search(&self) -> bool {
        self.services.iter().any(Service::uses_search)
    }

    /// Whether the exported stack holds Garage: it is asked for, and a service has an object step.
    pub fn uses_garage(&self) -> bool {
        self.pods.garage && self.services.iter().any(|s| !s.bucket_envs().is_empty())
    }

    /// Gives every untagged field an explicit protobuf number.
    ///
    /// Without it a field's number depends on its position, so deleting a field in the middle
    /// would renumber the following ones and break events already stored in Kafka.
    pub fn freeze_field_numbers(&mut self) {
        for m in &mut self.messages {
            let numbers = m.field_numbers();
            for (f, n) in m.fields.iter_mut().zip(numbers) {
                f.tag = Some(n);
            }
        }
    }

    /// A copy where the rows read by SQL steps are real messages, so that the validator and the
    /// generator can type `row.column` like any other path. Appended after the project's own
    /// messages: their indexes, which diagnostics refer to, do not change.
    pub fn with_sql_rows(&self) -> Project {
        // The `include` steps are played first, so that everything below sees the steps they stand for.
        let expanded = self.with_fragments();
        let mut out = expanded.clone();
        for svc in &expanded.services {
            for step in svc.handler_steps() {
                step.walk(&mut |s| {
                    // A select, or a step that returns the rows it wrote (`RETURNING`).
                    let Step::Sql {
                        id,
                        table,
                        columns,
                        joins,
                        column_as,
                        into: None,
                        ..
                    } = s
                    else {
                        return;
                    };
                    if columns.is_empty() {
                        return;
                    }
                    out.messages.push(Message {
                        name: sql_row_name(table, id),
                        kind: MessageKind::Row,
                        fields: svc
                            .sql_out_columns(table, joins, columns, column_as)
                            .iter()
                            .map(|o| {
                                let mut f = Field::new(&o.field, o.column.ty.field_type());
                                f.optional = o.optional;
                                f
                            })
                            .collect(),
                    });
                });
            }
        }
        out
    }

    /// The API schemas a route receives and the proto schemas an RPC receives, directly or inside another one: the only ones
    /// whose field rules are ever checked. Sorted, so that what is generated from it is stable.
    pub fn received_schemas(&self) -> std::collections::BTreeSet<&str> {
        let mut seen = std::collections::BTreeSet::new();
        for s in &self.services {
            seen.extend(self.schemas_within(s.routes.iter().map(|r| r.request.as_str())));
            seen.extend(self.schemas_within(s.rpcs.iter().map(|r| r.request.as_str())));
        }
        seen.retain(|n| {
            self.message(n)
                .is_some_and(|m| matches!(m.kind, MessageKind::Api | MessageKind::Proto))
        });
        seen
    }

    /// These schemas and the ones nested in them.
    pub fn schemas_within<'a>(
        &'a self,
        names: impl Iterator<Item = &'a str>,
    ) -> std::collections::BTreeSet<&'a str> {
        let mut seen = std::collections::BTreeSet::new();
        let mut todo: Vec<&str> = names.collect();
        while let Some(name) = todo.pop() {
            let Some(m) = self.message(name) else {
                continue;
            };
            if !seen.insert(m.name.as_str()) {
                continue;
            }
            todo.extend(m.fields.iter().filter_map(|f| match &f.ty {
                FieldType::Message { name } => Some(name.as_str()),
                _ => None,
            }));
        }
        seen
    }

    /// Whether checking a `name` means running rules: its own, or those of a schema nested in it.
    pub fn has_rules(&self, name: &str) -> bool {
        self.any_field(name, &|m, f| f.is_checked() || self.checks_uuid(m, f))
    }

    /// Whether checking a `name` also cleans it: an e-mail address is kept without the spaces around it, a SIRET without any.
    pub fn rules_clean(&self, name: &str) -> bool {
        self.any_field(name, &|m, f| {
            !f.normalize.is_empty()
                || f.rules.iter().any(Rule::cleans)
                // A blank one is made absent.
                || (f.optional && !f.repeated && self.checks_uuid(m, f))
        })
    }

    /// Whether a route checks that this field is a UUID, without any rule: the database would refuse it later, as an error of
    /// the server. A path parameter is checked where it is read, so a field that is nothing else is left to it.
    pub fn checks_uuid(&self, m: &Message, f: &Field) -> bool {
        if m.kind != MessageKind::Api || f.ty != FieldType::Uuid {
            return false;
        }
        let nested = || {
            self.messages
                .iter()
                .flat_map(|m| &m.fields)
                .any(|other| matches!(&other.ty, FieldType::Message { name } if *name == m.name))
        };
        let mut routes = self
            .services
            .iter()
            .flat_map(|s| &s.routes)
            .filter(|r| r.request == m.name)
            .peekable();
        let only_in_paths = routes.peek().is_some()
            && routes.all(|r| {
                crate::names::route_params(&r.path).is_ok_and(|params| params.contains(&f.name))
            });
        !only_in_paths || nested()
    }

    /// Whether a refused request is answered field by field (`code`, `fields`): the project sets a language, or has something
    /// that came with that answer. The others keep the text they have always answered.
    pub fn names_refused_fields(&self) -> bool {
        self.validation.language.is_some()
            || self.messages.iter().any(|m| {
                m.fields.iter().any(|f| {
                    !f.normalize.is_empty()
                        || !f.rule_messages.is_empty()
                        || !f.rules.iter().all(Rule::is_first_generation)
                        || (m.kind == MessageKind::Proto && !f.rules.is_empty())
                })
            })
    }

    /// Whether a rule of a schema the service receives is `wanted`.
    pub fn receives_rule(&self, service: &Service, wanted: impl Fn(&Rule) -> bool) -> bool {
        let routes = service.routes.iter().map(|r| r.request.as_str());
        let rpcs = service.rpcs.iter().map(|r| r.request.as_str());
        self.schemas_within(routes.chain(rpcs))
            .into_iter()
            .filter_map(|n| self.message(n))
            .any(|m| m.fields.iter().flat_map(|f| &f.rules).any(&wanted))
    }

    /// Whether a field of the schema, or of one nested in it, is `wanted`.
    fn any_field(&self, name: &str, wanted: &dyn Fn(&Message, &Field) -> bool) -> bool {
        fn walk<'a>(
            p: &'a Project,
            name: &'a str,
            wanted: &dyn Fn(&Message, &Field) -> bool,
            seen: &mut Vec<&'a str>,
        ) -> bool {
            if seen.contains(&name) {
                return false;
            }
            seen.push(name);
            let Some(m) = p.message(name) else {
                return false;
            };
            m.fields.iter().any(|f| {
                wanted(m, f)
                    || matches!(&f.ty, FieldType::Message { name } if walk(p, name, wanted, seen))
            })
        }
        walk(self, name, wanted, &mut Vec::new())
    }

    /// Brings a project saved by an older version up to date.
    pub fn migrate(&mut self) {
        if self.schema_version < 2 {
            // Producers used to be implicit: whoever had a Publish step on the topic.
            for t in &mut self.topics {
                for svc in &self.services {
                    let mut publishes = false;
                    for step in svc.handler_steps() {
                        step.walk(&mut |s| {
                            publishes |=
                                matches!(s, Step::Publish { topic, .. } if *topic == t.name)
                        });
                    }
                    if publishes && !t.producers.contains(&svc.name) {
                        t.producers.push(svc.name.clone());
                    }
                }
            }
        }
        if self.schema_version < 3 {
            // Before kinds, everything was a protobuf message: payloads of topics become events.
            let carried: Vec<String> = self.topics.iter().map(|t| t.message.clone()).collect();
            for m in self
                .messages
                .iter_mut()
                .filter(|m| m.kind != MessageKind::Api)
            {
                m.kind = if carried.contains(&m.name) {
                    MessageKind::Event
                } else {
                    MessageKind::Proto
                };
            }
        }
        if self.schema_version < 4 {
            // Before, an absent field of a request took its default: the fields stay as lenient as they were.
            for m in self
                .messages
                .iter_mut()
                .filter(|m| m.kind == MessageKind::Api)
            {
                for f in m.fields.iter_mut().filter(|f| !f.optional) {
                    f.lenient = true;
                }
            }
        }
        self.schema_version = SCHEMA_VERSION;
    }

    /// Whether the schema `message` can tell that a user's mailbox refused a mail: it has the texts of
    /// [`MAIL_FAILURE_FIELDS`] ([`MAIL_FAILURE_EVENT`] is a text too, if it is there).
    pub fn is_mail_failure(&self, message: &str) -> bool {
        let text = |f: &Field| {
            matches!(f.ty, FieldType::String | FieldType::Uuid) && !f.repeated && !f.optional
        };
        self.message(message).is_some_and(|m| {
            MAIL_FAILURE_FIELDS
                .iter()
                .all(|n| m.field(n).is_some_and(text))
                && m.field(MAIL_FAILURE_EVENT).is_none_or(text)
        })
    }

    /// Whether the schema `message` has the shape of a JWKS: `keys`, a list of a schema with the texts of a JWK
    /// ([`JWK_FIELDS`]). The event of a topic that carries keys has it.
    pub fn is_jwks(&self, message: &str) -> bool {
        self.message(message).is_some_and(|m| {
            m.field("keys").is_some_and(|keys| {
                keys.repeated
                    && matches!(&keys.ty, FieldType::Message { name } if self.message(name).is_some_and(|item| {
                        JWK_FIELDS.iter().all(|n| {
                            item.field(n).is_some_and(|f| {
                                f.ty == FieldType::String && !f.repeated && !f.optional
                            })
                        })
                    }))
            })
        })
    }

    /// Makes `service` publish the keys of its tokens (`key_envs`) on a topic, and returns the name of the topic: one
    /// that already carries a JWKS if the project has one (the service becomes one of its producers), otherwise a new
    /// topic `<service>.jwks` with its two event schemas. One partition: the records of a publisher are few and ordered.
    pub fn publish_jwks(&mut self, service: &str, key_envs: Vec<String>) -> Option<String> {
        self.service(service)?;
        let existing = self
            .topics
            .iter()
            .find(|t| self.is_jwks(&t.message))
            .map(|t| t.name.clone());
        let topic = match existing {
            Some(name) => name,
            None => {
                let free = |p: &Project, base: &str| -> String {
                    let mut name = base.to_string();
                    let mut n = 2;
                    while p.message(&name).is_some() {
                        name = format!("{base}{n}");
                        n += 1;
                    }
                    name
                };
                let item = free(self, "PublishedJwk");
                self.messages.push(Message {
                    name: item.clone(),
                    kind: MessageKind::Event,
                    fields: JWK_FIELDS
                        .iter()
                        .map(|n| Field::new(*n, FieldType::String))
                        .collect(),
                });
                let event = free(self, "PublishedJwks");
                let mut keys = Field::new("keys", FieldType::Message { name: item });
                keys.repeated = true;
                self.messages.push(Message {
                    name: event.clone(),
                    kind: MessageKind::Event,
                    fields: vec![keys],
                });
                let base = format!("{}.jwks", crate::names::snake(service).replace('_', "-"));
                let mut name = base.clone();
                let mut n = 2;
                while self.topic(&name).is_some() {
                    name = format!("{base}-{n}");
                    n += 1;
                }
                let position = self
                    .service(service)
                    .map(|s| Position {
                        x: s.position.x + 320.0,
                        y: s.position.y + 160.0,
                    })
                    .unwrap_or_default();
                self.topics.push(Topic {
                    name: name.clone(),
                    message: event,
                    partitions: 1,
                    replication_factor: default_replication(),
                    key_field: None,
                    producers: vec![],
                    position,
                });
                name
            }
        };
        if let Some(t) = self.topics.iter_mut().find(|t| t.name == topic)
            && !t.producers.iter().any(|p| p == service)
        {
            t.producers.push(service.to_string());
        }
        let svc = self.services.iter_mut().find(|s| s.name == service)?;
        svc.jwks_publish = Some(JwksPublish {
            topic: topic.clone(),
            key_envs,
        });
        Some(topic)
    }

    pub fn message(&self, name: &str) -> Option<&Message> {
        self.messages.iter().find(|m| m.name == name)
    }

    pub fn topic(&self, name: &str) -> Option<&Topic> {
        self.topics.iter().find(|t| t.name == name)
    }

    pub fn service(&self, name: &str) -> Option<&Service> {
        self.services.iter().find(|s| s.name == name)
    }
}

impl Message {
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// Protobuf number of each field, in declaration order. Explicit tags are kept; untagged
    /// fields take the smallest free numbers (skipping the reserved 19000-19999 range).
    pub fn field_numbers(&self) -> Vec<u32> {
        let used: std::collections::BTreeSet<u32> =
            self.fields.iter().filter_map(|f| f.tag).collect();
        let mut next = 1u32;
        self.fields
            .iter()
            .map(|f| {
                f.tag.unwrap_or_else(|| {
                    while used.contains(&next) || (19_000..=19_999).contains(&next) {
                        next += 1;
                    }
                    let n = next;
                    next += 1;
                    n
                })
            })
            .collect()
    }
}

/// Name of the (derived) message holding the row of a `Select` step: `OrdersRowO1`.
pub fn sql_row_name(table: &str, step_id: &str) -> String {
    let mut id: String = step_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if let Some(first) = id.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    format!("{}Row{id}", crate::names::pascal(table))
}

impl Service {
    /// The constraints a write on the table can break, each once.
    pub fn sql_constraints(&self, op: SqlOp, table: &Table) -> Vec<SqlConstraint> {
        let mut out: Vec<SqlConstraint> = vec![];
        let mut add = |name: String, reference: bool, columns: Vec<String>| {
            if !out.iter().any(|c| c.name == name) {
                out.push(SqlConstraint {
                    name,
                    reference,
                    columns,
                });
            }
        };
        if matches!(op, SqlOp::Insert | SqlOp::Upsert | SqlOp::Update) {
            for u in &table.uniques {
                add(u.name.clone(), false, u.columns.clone());
            }
            for i in table.indexes.iter().filter(|i| i.unique) {
                add(i.name.clone(), false, i.columns.clone());
            }
            let key = table.primary_key();
            if !key.is_empty() {
                let key = key.into_iter().map(String::from).collect();
                add(table.primary_key_name(), false, key);
            }
            for fk in &table.foreign_keys {
                add(fk.name.clone(), true, fk.columns.clone());
            }
        }
        // The rows of other tables that point at the one that goes or changes its key. A soft delete keeps it.
        if op == SqlOp::Update || (op == SqlOp::Delete && !table.soft_delete) {
            for fk in self.tables.iter().flat_map(|t| &t.foreign_keys) {
                let action = if op == SqlOp::Update {
                    fk.on_update
                } else {
                    fk.on_delete
                };
                if fk.ref_table == table.name
                    && !matches!(
                        action,
                        ReferentialAction::Cascade | ReferentialAction::SetNull
                    )
                {
                    add(fk.name.clone(), true, fk.ref_columns.clone());
                }
            }
        }
        out
    }

    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|t| t.name == name)
    }

    pub fn rpc(&self, name: &str) -> Option<&Rpc> {
        self.rpcs.iter().find(|r| r.name == name)
    }

    /// The top-level steps of every handler: RPCs, HTTP routes, consumers and jobs.
    pub fn handler_steps(&self) -> impl Iterator<Item = &Step> {
        self.rpcs
            .iter()
            .flat_map(|r| &r.steps)
            .chain(self.routes.iter().flat_map(|r| &r.steps))
            .chain(self.consumers.iter().flat_map(|c| &c.steps))
            .chain(self.jobs.iter().flat_map(|j| &j.steps))
    }

    /// The port the service answers HTTP on, if it does.
    pub fn answers_http(&self) -> Option<u16> {
        match self.kind {
            ServiceKind::Standard => self.http_port.filter(|_| !self.routes.is_empty()),
            ServiceKind::Mta | ServiceKind::Realtime => self.http_port,
        }
    }

    /// The services of the project its `httpCall` steps go to: the variable of each address, with the service.
    pub fn http_services(&self) -> std::collections::BTreeMap<&str, &str> {
        let mut called = std::collections::BTreeMap::new();
        for step in self.handler_steps() {
            step.walk(&mut |s| {
                if let Step::HttpCall {
                    base_url_env,
                    service: Some(service),
                    ..
                } = s
                {
                    called.insert(base_url_env.as_str(), service.as_str());
                }
            });
        }
        called
    }

    /// The topics the `verifyJwt` steps of the service read their keys from (the source `topic`).
    pub fn jwks_topics(&self) -> std::collections::BTreeSet<&str> {
        let mut topics = std::collections::BTreeSet::new();
        for step in self.handler_steps() {
            step.walk(&mut |s| {
                if let Step::VerifyJwt {
                    source: JwksSource::Topic { topic },
                    ..
                } = s
                {
                    topics.insert(topic.as_str());
                }
            });
        }
        topics
    }

    /// Whether a step of the service issues, checks or revokes an API key: its database then holds `api_keys`.
    pub fn uses_api_keys(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| {
                used |= matches!(
                    s,
                    Step::ApiKeyCreate { .. }
                        | Step::ApiKeyVerify { .. }
                        | Step::ApiKeyRevoke { .. }
                )
            });
        }
        used
    }

    /// Whether a step of the service reads or writes the cache: it then needs `DRAGONFLY_URL` (and the runtime its client).
    pub fn uses_cache(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| {
                used |= matches!(
                    s,
                    Step::CacheGet { .. }
                        | Step::CacheSet { .. }
                        | Step::CacheUpdate { .. }
                        | Step::CacheDelete { .. }
                )
            });
        }
        used
    }

    /// Whether a step of the service keeps, removes or searches documents of a search index: it then needs `MEILI_URL`, the
    /// queue table and the task that sends it.
    pub fn uses_search(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| {
                used |= matches!(
                    s,
                    Step::SearchPut { .. } | Step::SearchDelete { .. } | Step::SearchQuery { .. }
                )
            });
        }
        used
    }

    pub fn search_index(&self, name: &str) -> Option<&SearchIndex> {
        self.search_indexes.iter().find(|i| i.name == name)
    }

    /// Whether a step of the service writes the cache: a run then keeps those writes until its commit.
    pub fn writes_cache(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| {
                used |= matches!(
                    s,
                    Step::CacheSet { .. } | Step::CacheUpdate { .. } | Step::CacheDelete { .. }
                )
            });
        }
        used
    }

    /// Whether the service talks to the key-value server of the project (DragonflyDB) for itself: a shared rate limit, or
    /// the cache. It then needs `DRAGONFLY_URL`.
    pub fn uses_key_value(&self) -> bool {
        self.uses_shared_limit() || self.uses_cache()
    }

    /// Whether a step of the service issues or rotates a refresh token: its database then holds `refresh_tokens`.
    pub fn uses_refresh_tokens(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| {
                used |= matches!(s, Step::RefreshRotate { .. } | Step::RefreshRevoke { .. })
            });
        }
        used
    }

    /// Whether a step of the service asks about a feature flag: its database then holds `feature_flags`.
    pub fn uses_flags(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| used |= matches!(s, Step::Flag { .. }));
        }
        used
    }

    /// Whether a step of the service writes to or reads the audit journal: its database then holds `audit_events`.
    pub fn uses_audit(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| used |= matches!(s, Step::Audit { .. } | Step::AuditRead { .. }));
        }
        used
    }

    /// Whether a step of the service takes a number from a sequence: its database then holds `number_sequences`.
    pub fn uses_sequences(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| used |= matches!(s, Step::NextNumber { .. }));
        }
        used
    }

    /// The names the steps of the service are measured under (`metric`), sorted.
    pub fn measured_steps(&self) -> std::collections::BTreeSet<&str> {
        let mut names = std::collections::BTreeSet::new();
        for step in self.handler_steps() {
            step.walk(&mut |s| names.extend(s.metric()));
        }
        names
    }

    /// Whether a step of the service builds a PDF document: the runtime then brings the PDF module in (`pdf`).
    pub fn uses_pdf(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| used |= s.pdf_doc().is_some());
        }
        used
    }

    /// Whether a step of the service reads a workbook: the runtime then brings the `.xlsx` reader in (`xlsx`).
    pub fn uses_xlsx(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| used |= matches!(s, Step::XlsxRead { .. }));
        }
        used
    }

    /// Whether an expression of the service works in a time zone: the runtime then brings the zones in (`time-zones`).
    pub fn uses_time_zones(&self) -> bool {
        serde_json::to_string(self).is_ok_and(|json| {
            [
                "nowSeconds",
                "localDate",
                "localTime",
                "formatDateTime",
                "startOfDay",
                "addDays",
                "addMonths",
                "parseLocal",
            ]
            .iter()
            .any(|f| json.contains(&format!("\"func\":\"{f}\"")))
        })
    }

    /// Whether an expression of the service makes or reads a short identifier: the runtime then brings Sqids in (`short-id`).
    pub fn uses_short_ids(&self) -> bool {
        serde_json::to_string(self).is_ok_and(|json| {
            json.contains("\"func\":\"shortId\"") || json.contains("\"func\":\"fromShortId\"")
        })
    }

    /// Whether an expression of the service cleans an HTML text: the runtime then brings the sanitizer in (`html`). Looked for in
    /// the project's own JSON, which is where every expression of every step is, nested or not.
    pub fn uses_html_sanitizer(&self) -> bool {
        serde_json::to_string(self).is_ok_and(|json| json.contains("\"func\":\"sanitizeHtml\""))
    }

    /// Whether a call of the service has a circuit or a bulkhead: nothing is needed to build it (the runtime always holds it), but
    /// the generated code names the policy.
    pub fn uses_resilience(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| match s {
                Step::HttpCall {
                    circuit,
                    max_concurrent,
                    ..
                }
                | Step::CallRpc {
                    circuit,
                    max_concurrent,
                    ..
                } => {
                    used |= circuit.is_some() || max_concurrent.is_some();
                }
                _ => {}
            });
        }
        used
    }

    /// Whether a step of the service judges a password: the runtime then brings the estimator in (`password-strength`).
    pub fn uses_password_strength(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| {
                used |= match s {
                    Step::PasswordStrength { .. } => true,
                    Step::HashPassword { weakness, .. } | Step::VerifyPassword { weakness, .. } => {
                        weakness.is_some()
                    }
                    _ => false,
                }
            });
        }
        used
    }

    /// Whether a route of the service checks the solution of a challenge: its database then holds `challenge_uses`.
    pub fn uses_challenge_check(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| used |= matches!(s, Step::VerifyChallenge { .. }));
        }
        used
    }

    /// Whether a step of the service meters a use or checks a quota: its database then holds `usage_events`.
    pub fn uses_usage(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| used |= matches!(s, Step::Meter { .. } | Step::CheckQuota { .. }));
        }
        used
    }

    /// Whether a `rateLimit` of the service counts in the key-value server (`shared`): it then needs `DRAGONFLY_URL`.
    pub fn uses_shared_limit(&self) -> bool {
        let mut used = false;
        for step in self.handler_steps() {
            step.walk(&mut |s| used |= matches!(s, Step::RateLimit { shared: true, .. }));
        }
        used
    }

    /// The environment variables that name the buckets the object steps of the service use, once each.
    pub fn bucket_envs(&self) -> std::collections::BTreeSet<&str> {
        let mut envs = std::collections::BTreeSet::new();
        for step in self.handler_steps() {
            step.walk(&mut |s| {
                if let Step::ObjectPut { bucket_env, .. }
                | Step::ObjectGet { bucket_env, .. }
                | Step::ObjectDelete { bucket_env, .. }
                | Step::ObjectPresignGet { bucket_env, .. }
                | Step::ObjectPresignPut { bucket_env, .. } = s
                {
                    envs.insert(bucket_env.as_str());
                }
            });
        }
        envs
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_sample_project_conforms_to_the_derived_json_schema() {
        let schema = super::json_schema();
        let validator =
            jsonschema::validator_for(&schema).expect("the derived schema is a valid JSON Schema");
        let sample = serde_json::to_value(crate::sample::orders()).unwrap();
        let errors: Vec<String> = validator
            .iter_errors(&sample)
            .map(|e| format!("{} at {}", e, e.instance_path()))
            .collect();
        assert!(errors.is_empty(), "{errors:#?}");
        // And the schema is not vacuous: a step of an unknown type is refused.
        let mut broken = sample.clone();
        broken["services"][0]["rpcs"][0]["steps"][0]["type"] = "teleport".into();
        assert!(!validator.is_valid(&broken));
    }

    #[test]
    fn a_project_saved_before_required_fields_keeps_its_defaults() {
        let mut json = serde_json::to_value(crate::sample::orders()).unwrap();
        json["schemaVersion"] = 3.into();
        // A file of version 3 has no `lenient` at all.
        for m in json["messages"].as_array_mut().unwrap() {
            for f in m["fields"].as_array_mut().unwrap() {
                f.as_object_mut().unwrap().remove("lenient");
            }
        }
        let mut p: Project = serde_json::from_value(json).unwrap();
        assert!(
            p.message("PlaceOrderBody")
                .unwrap()
                .fields
                .iter()
                .all(|f| !f.lenient)
        );
        p.migrate();
        assert_eq!(p.schema_version, SCHEMA_VERSION);
        assert!(
            p.message("PlaceOrderBody")
                .unwrap()
                .fields
                .iter()
                .all(|f| f.lenient)
        );
        // Events are not read from a request: untouched.
        assert!(
            p.message("OrderCreated")
                .unwrap()
                .fields
                .iter()
                .all(|f| !f.lenient)
        );
        // A new field is required unless it says otherwise.
        assert!(!Field::new("x", FieldType::String).lenient);
    }

    #[test]
    fn migrating_declares_the_services_that_already_publish() {
        let mut p = crate::sample::orders();
        for t in &mut p.topics {
            t.producers.clear();
        }
        for m in p.messages.iter_mut().filter(|m| m.kind != MessageKind::Api) {
            m.kind = MessageKind::Proto;
        }
        p.schema_version = 1;
        p.migrate();
        // Version 4: the fields of the API schemas stay as lenient as they were (an absent field took its default).
        for m in p.messages.iter_mut().filter(|m| m.kind == MessageKind::Api) {
            assert!(m.fields.iter().all(|f| f.lenient || f.optional));
            for f in &mut m.fields {
                f.lenient = false;
            }
        }
        assert_eq!(p, crate::sample::orders());
        let kind = |p: &Project, n: &str| p.message(n).unwrap().kind;
        assert_eq!(kind(&p, "OrderCreated"), MessageKind::Event);
        assert_eq!(kind(&p, "CreateOrderRequest"), MessageKind::Proto);
        assert_eq!(kind(&p, "Customer"), MessageKind::Proto);
        // Migrating again changes nothing.
        let again = p.clone();
        p.migrate();
        assert_eq!(p, again);
    }

    #[test]
    fn projects_saved_before_the_outbox_get_the_default() {
        let p: Project = serde_json::from_str(r#"{"name":"Old"}"#).unwrap();
        assert_eq!(p.outbox.max_attempts, DEFAULT_OUTBOX_ATTEMPTS);
        let p: Project = serde_json::from_str(r#"{"name":"Old","outbox":{}}"#).unwrap();
        assert_eq!(p.outbox.max_attempts, DEFAULT_OUTBOX_ATTEMPTS);
    }

    use super::*;

    fn message(names: &[&str]) -> Message {
        Message {
            kind: Default::default(),
            name: "M".into(),
            fields: names
                .iter()
                .map(|n| Field::new(*n, FieldType::String))
                .collect(),
        }
    }

    #[test]
    fn frozen_numbers_survive_deleting_a_field() {
        let mut p = Project::new("p");
        p.messages.push(message(&["a", "b", "c"]));
        p.freeze_field_numbers();
        assert_eq!(p.messages[0].field_numbers(), vec![1, 2, 3]);

        // Removing `b` must not renumber `c`.
        p.messages[0].fields.remove(1);
        assert_eq!(p.messages[0].field_numbers(), vec![1, 3]);
    }

    #[test]
    fn untagged_fields_without_freezing_would_shift() {
        let mut m = message(&["a", "b", "c"]);
        m.fields.remove(1);
        assert_eq!(
            m.field_numbers(),
            vec![1, 2],
            "this is why numbers are frozen"
        );
    }

    #[test]
    fn freezing_skips_the_reserved_range_and_keeps_explicit_tags() {
        let mut m = message(&["a", "b"]);
        m.fields[0].tag = Some(2);
        assert_eq!(m.field_numbers(), vec![2, 1]);
    }
}
