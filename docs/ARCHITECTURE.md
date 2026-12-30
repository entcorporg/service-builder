# Architecture

## Vue d'ensemble

```mermaid
flowchart LR
  subgraph app["Application de bureau (egui)"]
    UI["crates/sb-egui — fenêtre egui"]
  end
  UI --> APP["sb-app<br/>analyze · open · save · export"]
  CLI["sb (CLI)"] --> APP
  APP --> GEN["sb-codegen<br/>.proto · Rust · Cargo · compose"]
  APP --> MODEL["sb-model<br/>modèle · typage · validation"]
  GEN --> MODEL
  GEN -- "écrit" --> OUT[("workspace Cargo généré")]
```

| Crate / dossier | Rôle |
| --- | --- |
| `crates/sb-model` | Le document : `Project`, `Service`, `Topic`, `Message`, `Step`… (JSON camelCase), règles de nommage, typage léger des mappings, validation avec diagnostics. Aucune dépendance à l'interface ni au générateur. |
| `crates/sb-codegen` | Du modèle vers un workspace Cargo : `.proto`, crate `contracts`, crate `runtime` embarquée, un crate par service, `docker-compose.yml`. Pur et déterministe. |
| `crates/sb-app` | Services applicatifs partagés par l'app et le CLI `sb` : `analyze` (validation + génération + rustfmt), ouvrir/sauver, exporter, fichiers de l'infrastructure (`infra`), stockage des projets sur S3 (`s3`, `store`), les commandes `sb` (`cli`), l'édition par les agents (`agent`) et leurs markdowns (`kit`), et la logique d'édition sans fenêtre : formulaires d'étapes (`stepform`), renommages en cascade (`rename`), portée des variables (`scope`). |
| `crates/sb-egui` | L'application (paquet `service-builder`, egui/eframe sur wgpu) au-dessus de `sb-app` : coque (`app.rs`, `header.rs`), pages (`pages/`), thème (`theme.rs`, `fonts.rs`, `icons.rs`). |

## Le modèle de projet

Un projet est un fichier JSON (`schemaVersion`, `messages`, `topics`, `services`). Les projets enregistrés par une version
plus ancienne sont migrés à l'ouverture (producteurs déclarés, types de schémas déduits : la charge utile d'un topic
devient un `event`, le reste un `proto`). C'est la seule source de
vérité : le canvas, l'inspecteur et le code généré en sont des vues.

- **Schémas** : un schéma est un ensemble de champs nommé, avec un **type** qui dit à quoi il sert :
  - `event` : la charge utile d'un topic Kafka ;
  - `proto` : une requête ou réponse gRPC, et les types partagés (un `Customer` imbriqué dans un événement et
    dans une requête, par exemple) ;
  - `api` : le corps, les paramètres et la réponse d'une route HTTP (voir [API HTTP](#api-http)) ; ils sont aussi lus et
    écrits en JSON.

  Les règles sont vérifiées : un topic ne transporte qu'un `event` (`E_TOPIC_MESSAGE_KIND`), un RPC n'utilise que
  des `proto` (`E_RPC_MESSAGE_KIND`), et les `api` ne se mélangent pas aux deux autres, ni en imbrication
  (`E_SCHEMA_KIND_MIX`). Les `event` et `proto` peuvent s'imbriquer (ils sont tous deux en protobuf), ce qui
  permet de copier un champ d'une requête vers un événement sans conversion. Tous les schémas sont des messages
  protobuf ; chaque champ a un **numéro stable** (`tag`) : une fois des événements écrits dans Kafka,
  renuméroter casserait les consumers. L'éditeur attribue un numéro à la création et ne le réutilise pas tant que le
  champ existe ; le générateur numérote les champs sans `tag` dans l'ordre.
  Deux types de champ servent aux réponses : **JSON libre** (`{"kind":"json"}` : n'importe quelle valeur JSON, rendue telle
  quelle ; c'est un texte JSON en protobuf et dans les flux, et `{}` dans OpenAPI) et **dictionnaire**
  (`{"kind":"map","value":<type simple>}` : `map<string, V>` en protobuf, un objet JSON aux clés triées, `additionalProperties`
  dans OpenAPI ; ni optionnel ni liste).
- **Topics** : un topic transporte exactement un type de message ; un champ clé optionnel donne la clé de partition
  (l'ordre est garanti par clé).
  Un topic déclare ses **producteurs** : les services propriétaires de l'événement. Une étape *Publier* dans un
  autre service est une erreur (`E_NOT_PRODUCER`). On les déclare en tirant une flèche service → topic, dans la
  section « Producteurs » du topic, ou implicitement en ajoutant une étape *Publier* (le service est alors déclaré).
  Un producteur sans étape *Publier* donne un avertissement. Les projets enregistrés avant (`schemaVersion` 1) sont
  migrés à l'ouverture : tout service qui publiait sur un topic en devient producteur.
- **Services** : des RPC (gRPC), des routes HTTP, des consumers (Kafka) et des tâches planifiées. Chacun contient une **liste d'étapes**.
- **Étapes** : `log`, `let`, `publish`, `publishLive`, `liveGrants`, `sessionTrace`, `sessionRevoke`, `callRpc`, `include` (rejoue un fragment du service), `branch` (étapes imbriquées), `forEach` (une boucle, étapes imbriquées), `respond`, `fail`, `requirePermission` (403 si la liste de permissions du jeton ne contient pas la permission), `rateLimit`, `checkQuota`, `verifyChallenge`, `passwordStrength`, `apiKeyVerify`, `apiKeyRevoke`, `refreshRotate`, `refreshRevoke` et `verifyHmac` (routes HTTP), `cacheGet`, `cacheSet`, `cacheUpdate`, `cacheDelete`, `searchPut`, `searchDelete`, `searchQuery`, `meter`, `nextNumber`, `audit`, `auditRead`, `flag`, `apiKeyCreate`, `sql`, `httpCall`, `hashPassword`, `verifyPassword`, `randomToken`, `sha256`, `encrypt`, `decrypt`, `signJwt`, `verifyJwt`, `jwks`, `pdfDocument`, `pdfText`, `pdfColumns`, `pdfTable`, `pdfFields`, `pdfImage`, `pdfSeparator`, `pdfRender` (voir [Documents PDF](#documents-pdf)), `code`.
  Une liste d'étapes est un arbre (pas un graphe arbitraire) : cela se génère en Rust structuré et s'édite comme
  une pile de blocs, comme dans un page builder.

### Noms

Les noms saisis deviennent des identifiants Rust, protobuf et Kafka. On n'accepte que les noms dont la
conversion est sans perte (`order_id` reste `order_id`, `HTTPServer` est refusé car prost le transformerait en
`HttpServer`). Ainsi `input.order_id` dans l'éditeur est exactement `input.order_id` dans le Rust généré.

### Expressions et typage

Une valeur est un **champ** (`input.customer.name`), un **littéral**, ou du **Rust brut**. Les deux premiers sont
typés (`sb-model/src/typing.rs`) : un chemin se résout champ par champ, et il peut remplir un champ cible s'il a le
même type, ou s'il s'élargit en `optional`. Les messages étant des `Option<Msg>` en prost, lire à travers un message
absent donne la valeur par défaut (`.as_ref().map(..).unwrap_or_default()`).

Un **`uuid`** est un texte (`string` en protobuf, `String` en Rust) qui a son propre type dans l'éditeur : un littéral
doit être un UUID bien formé (`8-4-4-4-12` chiffres hexadécimaux, sinon `E_TYPE_MISMATCH`), et une colonne `uuid` se
lit comme un `uuid`. Il se convertit librement vers et depuis `string` (les deux sont du texte, et refuser aurait cassé
les projets qui écrivent un texte dans une colonne `uuid`) : un texte qui n'en est pas un échoue à l'exécution, au
cast `$n::uuid` de la base. L'étape **Variable** (`let`) porte les indicateurs `optional` (`Option<T>`, le littéral
`null` pour « absent ») et `repeated` (`Vec<T>`, un tableau JSON pour littéral), jamais les deux (`E_LET_TYPE`) ; un
schéma peut être une liste mais jamais optionnel, sa présence étant implicite. Les chemins vers une variable
optionnelle ou liste suivent les règles ci-dessus : une valeur simple s'élargit en optionnelle, une liste ne remplit
qu'une liste.

#### La logique d'un flux, sans Rust

Quatre ajouts au modèle (additifs : les projets existants s'ouvrent à l'identique) rendent inutiles l'étape *Code* et
les expressions brutes pour la logique courante. Le typage est une seule fonction, `typing::expr_type`, que partagent
la validation et la génération.

- **Texte avec des valeurs** : `{"kind":"template","template":"Commande {input.id} de {client.nom}"}`. Chaque `{chemin}`
  est une valeur simple (texte, nombre, booléen, uuid) écrite en texte ; `{{` et `}}` sont des accolades (`E_TEMPLATE`).
- **Opérations** : `{"kind":"call","func":"add","args":[...]}`. Le nombre d'arguments et leurs types sont fixés par
  opération (`E_EXPR_TYPE`, `E_TYPE_MISMATCH`, avec le pointeur de l'argument fautif) :
  - texte : `concat` (autant de textes qu'on veut), `lower`, `upper`, `trim`, `length` (caractères, int64),
    `contains`, `startsWith`, `endsWith` (bool), `replace`, `split` (liste de textes), `join` ;
  - nombres : `add`, `sub`, `mul`, `div`, `rem`, `min`, `max` sur deux nombres **du même type** (un littéral prend le
    type de l'autre côté, ou celui que le contexte attend) ; `round`, `floor`, `ceil` (float/double vers int64) ;
    `toInt32`, `toInt64`, `toDouble`, `toText` ; `parseInt64` et `parseDouble` donnent un nombre **optionnel**
    (absent si le texte n'en est pas un). Aucune conversion n'est implicite ;
  - valeurs : `default(optionnel, repli)` (le repli a le type de la valeur), `newUuid`, `listLength` (int64) ;
  - booléens : `eq`, `ne`, `lt`, `lte`, `gt`, `gte` comparent deux valeurs simples du même type et rendent un bool (pour
    remplir un champ bool sans `branch` : `gt(total, 0)`) ; un littéral prend le type de l'autre côté ; une valeur
    optionnelle passe d'abord par `default`. `and(a, b, …)`, `or(a, b, …)` et `not(a)` les combinent ;
  - listes : `at(liste, index)` donne l'élément d'une liste de valeurs simples (le premier est 0), **absent** si la liste est
    plus courte : `default(at(split(nom, " "), 0), "")`. Les objets d'une liste se lisent avec `forEach` ;
  - `padLeft(texte, longueur, caractère)` complète à gauche sans jamais couper : `padLeft(toText(n), 4, "0")` donne `0042`
    (un numéro `FA-2026-0042` s'écrit avec `concat`) ;
  - écriture des nombres : `formatNumber(nombre, décimales, langue)` donne le texte qu'une personne lit, avec 0 à 6
    décimales (arrondi au plus proche) et les milliers groupés à la façon de la langue (`formatNumber(1234.5, 2, "fr")` :
    `1 234,50`, avec une espace insécable ; `"en"` : `1,234.50` ; `"de"` : `1.234,50` ; une langue inconnue s'écrit comme
    l'anglais) ; `formatCents(centimes, langue)` écrit un montant gardé en centimes entiers (int64), sans passer par un
    flottant : `formatCents(123450, "fr")` est `1 234,50`.

  **Comportement défini** : l'arithmétique entière est vérifiée (`checked_*`) : un dépassement ou une division par zéro
  est une erreur interne (500, journalisée), jamais un retour à zéro silencieux ; `round`, `toInt32` et `toInt64`
  refusent de la même façon un nombre hors limites ou NaN. Les flottants suivent IEEE (division par zéro : l'infini).
  Ces appels passent par `eda_runtime::logic` (source : `templates/runtime/logic.rs`, avec ses tests).
- **Conditions** : `compare` accepte une opération de chaque côté (`length(x) >= 3`) ; s'ajoutent `and` / `or`
  (`conditions`), `not` (`condition`), `present` / `absent` (une valeur optionnelle ou un champ de schéma,
  `E_PRESENCE_TYPE`), `empty` (un texte ou une liste, `E_EMPTY_TYPE`), `in` (une valeur parmi une liste de
  valeurs du même type simple) et `test` (une valeur booléenne : une variable, ou `contains(...)`). Un groupe vide
  vaut vrai (`and`) ou faux (`or`) et donne `W_EMPTY_LOGIC`.
- **Objet** : `{"kind":"object","schema":"PageInfo","fields":[{"field":"number","value":<expr>}, ...]}` construit une valeur
  d'un schéma champ par champ, partout où ce schéma est attendu : un `let`, un champ de `respond` (donc un objet imbriqué
  dans la réponse, sur plusieurs niveaux), un élément ajouté à une liste. Chaque champ est typé comme une affectation
  (`E_UNKNOWN_FIELD`, `E_TYPE_MISMATCH`) ; un champ non cité prend sa valeur par défaut. `pageCount(total, taille)` donne le
  nombre de pages (int64, 0 pour aucune ligne) : `{items, page: {number, size, total_items, total_pages}}` s'écrit ainsi.
- **Liste qui grandit** : `{"type":"append","list":"lignes","value":<expr>}` ajoute un élément à une variable liste
  **modifiable** (`let` avec `repeated` et `mutable`, littéral `[]` pour une liste de schémas), y compris dans un `forEach`
  (`E_APPEND_LIST`, `E_ASSIGN_IMMUTABLE`, `E_TYPE_MISMATCH`).
- **Réassignation** : un `let` avec `"mutable": true` peut recevoir une autre valeur par `{"type":"assign","name":"x","value":<expr>}`, y compris dans une condition ou une boucle (du même type ; sinon `E_ASSIGN_IMMUTABLE` ou `E_UNKNOWN_VAR`).
- **Boucle** : `{"type":"forEach","item":"ligne","list":<expr>,"steps":[...]}` répète les étapes pour chaque élément
  d'une liste (un champ répété, une variable liste, les lignes d'un `sql` avec `many`). `item` est une variable du
  corps seulement (un texte, un nombre ou un schéma lu par `ligne.champ`) ; elle ne peut pas masquer une variable du
  flux (`E_VAR_SHADOW`) et ce qui est lié dans le corps ne ressort pas. Le corps partage **la transaction** du
  handler : un `sql` y est écrit dans la même transaction, et un `fail` (ou une erreur) arrête la requête entière,
  annulant les écritures déjà faites. Une étape `respond` y est refusée (`E_RESPOND_IN_LOOP`), elle répondrait
  une fois par élément ; la liste doit être typée (`E_FOREACH_LIST`). Génération : `for item in liste.clone() { .. }`.

Syntaxe compacte (`sb_app::stepform`) : `add(input.qty, 1)`, `default(input.note, "-")`,
`object(PageInfo, number = number, total_pages = pageCount(total, size))`,
`template("Commande {input.id}")` ; conditions `a == 1 and not b is empty`, `x is present`, `x is absent`,
`x in ["a", "b"]`, `contains(a, "x")`, avec parenthèses (`or` lie moins fort que `and`). Dans une opération, le Rust brut
s'écrit `rust("code")`. Dans l'interface, tout se choisit (modes *Texte* et *Opération* de chaque valeur, éditeur de
condition en arbre, carte *Pour chaque*) ; l'échantillon `sample::add_basket_lines` les utilise.

Le Rust brut n'est pas typé : c'est l'échappatoire. Sa syntaxe est tout de même vérifiée avec `syn`, avec le chemin
exact de l'étape fautive.

`sb_app::scope` reprend ces règles pour **lister** les variables lisibles à une étape (dans les formulaires) ; le
validateur reste l'autorité.

### Diagnostics

Chaque diagnostic porte un `code` stable (`E_UNKNOWN_TOPIC`…), un message et un **JSON pointer** vers l'élément
(`/services/0/rpcs/1/steps/2/then/0`). L'UI s'en sert pour afficher le badge sur le bon nœud ou la bonne étape.

Le panneau **Problèmes** (`problems.rs`, redimensionnable par son bord haut quand il est ouvert) dit aussi l'endroit en
clair : `locate::place` suit le pointeur dans le JSON du projet et nomme chaque élément traversé
(`Service Auth › Route POST /totp › Étape 6 · Répondre › Champ secret › value`). Un clic y mène (`locate::go`) : la
page des étapes pour une route, sinon le service, le topic ou le schéma sélectionné sur le canvas, ou la page Infra.

## Le code généré

```mermaid
flowchart LR
  O["Orders<br/>gRPC CreateOrder"] -- "publie" --> T1(("orders.created"))
  T1 --> P["Payments<br/>consumer"]
  P -- "publie" --> T2(("payments.completed"))
  P -- "publie" --> T3(("payments.failed"))
  T2 --> N["Notifications"]
  T3 --> N
  N -. "gRPC CancelOrder" .-> O
```

- **Canevas** : un nœud déplacé est aimanté par les autres : à moins de 8 pixels (quel que soit le zoom), un de ses bords s'aligne sur un bord d'un autre nœud, son milieu sur un milieu (les flèches joignent les milieux : alignés, elles sont droites) ; la ligne d'alignement s'affiche pendant le geste et **Alt** déplace librement (`Graph::snap`). Un service temps réel ne consomme aucun topic : son nœud liste les événements que les étapes `publishLive` lui envoient par le pub/sub (`LIVE <événement>`), et une flèche en pointillés (« temps réel ») part de chaque service qui en envoie.
- **Mesures (`metric`)** : toute étape (sauf `include`) accepte `"metric": "<nom>"` (minuscules, chiffres, `_`). Chaque exécution compte alors dans `sb_step_runs_total{service, step, outcome}` (`ok` : le flux a continué ; `stopped` : l'étape l'a terminé, par une erreur, un refus ou une réponse) et sa durée dans l'histogramme `sb_step_duration_seconds{service, step}` (bornes de 1 ms à 10 s). Deux étapes du même nom s'additionnent dans la même série. Le générateur entoure le code de l'étape de `eda_runtime::metrics::measure("<nom>")` … `.done()` : un `?` ou un `return` entre les deux lâche le garde, compté `stopped`. Rien n'est mesuré tant que le projet ne dit pas où vont les chiffres : `"metrics":{"exporters":["prometheus","otlp","loki"]}` à sa racine (panneau du projet, section « Métriques »), sinon `W_METRIC_NO_EXPORTER`. Les chiffres sont en mémoire, par instance (`runtime/src/metrics.rs`, feature `metrics`, `metrics-push` pour OTLP et Loki) :
  - **Prometheus** : `GET /metrics` sur un port à part, `METRICS_PORT` (9464 + rang du service), protégé comme celui des services prêts à l'emploi (`Authorization: Bearer $METRICS_TOKEN`, ou `METRICS_ALLOW_OPEN=true`).
  - **OpenTelemetry** : OTLP/HTTP en JSON vers `OTEL_EXPORTER_OTLP_METRICS_ENDPOINT` ou `OTEL_EXPORTER_OTLP_ENDPOINT` + `/v1/metrics`, toutes les `OTEL_METRIC_EXPORT_INTERVAL` ms, en-têtes `OTEL_EXPORTER_OTLP_HEADERS` ; métriques `sb.step.runs` (somme cumulative) et `sb.step.duration` (histogramme), ressource `service.name`.
  - **Loki** : une ligne `{"duration_ms": …, "trace_id": "…"}` par exécution (le `trace_id` de la requête, s'il y en a une) dans le flux `{service, step, outcome, source="sb_step"}`, poussée vers `LOKI_URL` toutes les `LOKI_PUSH_EVERY_MS` (2000) ; `LOKI_TENANT`, `LOKI_AUTH` ; 10 000 lignes en attente au plus.
  - Limites : pas d'étiquettes libres par étape, pas de spans exportés (seul l'identifiant de trace suit la requête, voir ci-dessous) ; le compose généré ne câble pas ces variables ni un Prometheus, c'est au déploiement de le faire.
- **Trace d'une requête** (`eda_runtime::trace`, source : `templates/runtime/trace.rs`, avec ses tests) : chaque requête a un identifiant qui la suit d'un service à l'autre, au format W3C `traceparent` (`00-<trace id>-<span id>-01`). Rien à modéliser, c'est toujours actif.
  - **Entrées** : l'en-tête `traceparent` d'une requête HTTP (middleware `traced`, couche la plus externe du routeur), la métadonnée `traceparent` d'un appel gRPC, l'en-tête `traceparent` d'un enregistrement Kafka (`eda_runtime::consume`). Absent ou invalide : une trace neuve. Chaque exécution d'un job périodique a aussi la sienne.
  - **Pendant** : la requête tourne dans un span `tracing` (`Trace::span`, posé avec `.instrument(...)`). Toutes ses lignes de log portent `request{trace_id=…}` ; `eda_runtime::trace::current()` relit la trace.
  - **Sorties** : la réponse HTTP porte `traceparent` ; les étapes `httpCall` et la passerelle GraphQL l'envoient (un en-tête du même nom posé par l'étape le remplace) ; les clients gRPC vers les autres services l'ajoutent (intercepteur dans `app/ctx.rs`) ; un événement mis dans l'outbox garde le `traceparent` de la requête (colonne `outbox.traceparent`, ajoutée au démarrage) et le relais le publie en en-tête Kafka, y compris vers la DLQ.
  - **Tâches lancées** : `tokio::spawn(travail)` sort du span, la tâche perd la trace (logs sans `trace_id`, rien de propagé). Il faut lui passer le span : `eda_runtime::trace::spawn(travail)` ou `tokio::spawn(travail.in_current_span())` ; pour `spawn_blocking`, `eda_runtime::trace::blocking(|| …)` (le hachage des mots de passe le fait). Aucune étape générée ne lance de tâche pour une requête aujourd'hui ; les tâches de fond (relais de l'outbox, consommateurs, exporteurs) n'appartiennent à aucune requête.
  - Le span reste actif quel que soit `RUST_LOG` (même `off`, ou un filtre par cible) : la propagation ne dépend pas du niveau de log. En revanche une ligne n'affiche `trace_id` que si le filtre laisse passer la cible `eda_runtime::trace` (`RUST_LOG=info,orders=debug` oui, `RUST_LOG=orders=debug` seul non).
  - Limites : les services prêts à l'emploi (mailer, temps réel) ne lisent ni n'écrivent `traceparent` ; pas d'export de spans vers un collecteur.
- **Fragments partagés** : le projet porte aussi, à sa racine, `"fragments":[...]` : des fragments que l'`include` de **n'importe quel service** joue (la vérification du jeton commune à tous). Chaque service en reçoit sa copie dépliée, il n'y a pas de code commun à l'exécution. Un fragment partagé n'inclut que des fragments partagés ; un nom désigne un seul fragment (un service ne peut pas en avoir un du nom d'un partagé, `E_FRAGMENT_DUPLICATE`). Dans l'éditeur ils s'écrivent dans le panneau du projet (rien de sélectionné sur le canevas, section « Fragments partagés »), et l'étape « Fragment » choisit dans une liste ceux du service puis les partagés. Copier un service emporte les fragments partagés qu'il joue.
- **Fragments** : un service peut porter `"fragments":[{"name":"garde","steps":[...]}]` ; `{"type":"include","id":"g1","fragment":"garde"}` joue ces étapes sur place (ce qu'elles lient reste visible après). Le validateur et le générateur travaillent sur une copie dépliée (les étapes d'un fragment prennent l'id `<include>__<étape>`) ; une erreur dans un fragment s'affiche sur l'`include`. Un fragment peut en inclure un autre, jamais lui-même. Limite : un fragment jamais inclus n'est pas vérifié. **Ce qu'un fragment peut lire** est ce que lui donne chaque handler qui le joue, à l'endroit de l'`include` : `input` et ses champs, et ce qui a tourné avant. L'éditeur propose donc, dans un fragment, ce que **tous** ses `include` donnent avec le même type (`input.token` dès que chaque route qui le joue a un texte `token` dans sa requête, même si les schémas diffèrent ; `input` entier seulement s'ils partagent un schéma) ; tant qu'aucune route ne le joue, il propose les champs `input` des routes du service. Pour une garde de jeton commune, chaque route déclare donc dans sa requête le même champ (`token`, lu de l'en-tête `Authorization` ou du cookie), et ce que le fragment lie (`claims`) se lit après l'`include`.
- **Contrats** : un seul `.proto` (package = nom du projet). `protox` le compile en Rust pur, donc **pas de `protoc`**
  à installer. Les noms de topics deviennent des constantes (`topics::ORDERS_CREATED`).
- **Runtime** (`crates/sb-codegen/templates/runtime`) : écrit tel quel dans chaque export. Il contient tout ce qui
  n'a pas à varier : producer idempotent (un seul par processus, `Producer::shared`, créé au premier envoi : chacun a ses
  threads, qui coûtent du CPU même au repos), création des topics au démarrage (avec attente du broker),
  `consume()` at-least-once avec [reprises et DLQ](#reprises-et-files-derreurs-des-consumers), et l'[outbox](#persistance-et-outbox).
- **Un service = un binaire**, organisé par responsabilité :

  ```
  services/payments/src/
  ├── main.rs              la séquence de démarrage, rien d'autre
  ├── app/                 config.rs (env), ctx.rs (base de données + clients gRPC), bootstrap.rs (topics, base, attente)
  ├── transport/           comment l'extérieur atteint le service
  │   ├── grpc.rs          le serveur tonic : traduit et délègue à flows::rpc
  │   ├── http/            les routes pour le front (axum) : traduit le JSON et délègue à flows::api
  │   │   ├── mod.rs       le routeur, les erreurs, les vérifications partagées (règles des schémas)
  │   │   └── auth/login.rs   le handler de `POST /auth/login`, et ce que son corps doit porter
  │   ├── kafka.rs         les abonnements : topic, groupe, type de message → flows::consumers
  │   └── outbox.rs        le relais qui publie les événements mis en file par les flows
  ├── flows/               la logique dessinée : rpc.rs, consumers.rs, jobs.rs (une fonction par RPC, consumer, tâche)
  │   └── api/auth/login.rs    le flow de `POST /auth/login`
  └── sql/                 le texte des requêtes, un fichier par flow, dans le même arbre
      ├── api/auth/login.rs    `pub const SELECT_CREDENTIALS_D3: &str = "SELECT ..."`
      └── consumers/, rpc/, jobs/
  ```

  **Un fichier par route**, dans les dossiers de son chemin : les segments fixes sauf le dernier (les paramètres `{id}` n'en
  font pas), puis le nom de la route. `POST /auth/login` (`login`) est `auth/login.rs`, `GET /orders/{id}` (`get_order`) est
  `orders/get_order.rs`, et `GET`, `PATCH`, `DELETE /me` sont trois fichiers (`read_me.rs`, `rename_me.rs`, `forget_me.rs`).
  Un segment devient un nom de module : `.well-known` → `well_known`, `2fa` → `_2fa`, `type` → `type_` ; une route qui porte le
  nom d'un dossier voisin prend `_route`. Le même chemin sert sous `flows/api/`, `transport/http/` et `sql/api/` : le flow, son
  handler et ses requêtes se retrouvent au même endroit des trois arbres. Le flow lit ses requêtes par leur nom
  (`use crate::sql::api::auth::login as sql;` puis `sqlx::query(sql::SELECT_CREDENTIALS_D3)`), le nom dit ce qu'elle fait, sur
  quelle table, à quelle étape. Un handler voit ce que `http/mod.rs` partage (`use crate::transport::http::*;` : un module voit
  les éléments privés des modules qui l'entourent), et il est visible du seul module `http` (`pub(in crate::transport::http)`).

  Un transport ne contient aucune logique métier et les flows ne connaissent ni tonic ni rdkafka : ajouter un
  transport (WebSocket, par exemple) ne touche pas aux flows. Les fichiers inutiles ne sont pas générés (pas de
  `grpc.rs` sans RPC, pas de `http/` sans route, pas de `kafka.rs` sans consumer, pas de `outbox.rs` si le service ne publie rien,
  pas de `sql/` sans requête).
- Les adresses se règlent par variables d'environnement : `KAFKA_BROKERS`, `<SERVICE>_PORT`, `<SERVICE>_HTTP_PORT`,
  `<SERVICE>_URL`, `<SERVICE>_DATABASE_URL`, `OUTBOX_MAX_ATTEMPTS`, `CORS_ORIGINS`. Sans elles, les adresses sont celles de la
  machine (`localhost`), sauf avec `APP_ENV=production` : un service (mail compris) refuse alors de démarrer, avant toute
  connexion, tant que `<SERVICE>_DATABASE_URL`, `KAFKA_BROKERS` (s'il publie ou consomme) ou la `<SERVICE>_URL` d'un service
  qu'il appelle par `callRpc` est absente ou vide, et l'erreur les nomme toutes (`eda_runtime::check_addresses`).

### API HTTP

Un service peut aussi recevoir des requêtes **HTTP du front** : ce sont ses **routes** (section « API HTTP » de
l'inspecteur), à côté des RPC et des consumers. Une route a une méthode (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`), un
chemin, un schéma `api` de requête, un schéma `api` de réponse, un statut de succès (200, 201 ou 202) et une liste
d'étapes, exactement comme un RPC (y compris *Publier* : l'événement passe par l'outbox).

- **Routes internes** : une route marquée `internal` (page de la route, « Accès : Interne ») est pour les **autres services
  de la pile**, jamais pour l'extérieur : un JWKS, une recherche qu'un autre service fait. Trois choses en découlent. Le
  **proxy** ne lui envoie rien : elle sort des chemins publics, et quand un préfixe la couvrirait (`/orders/{id}/sync` sous
  `/orders`), la règle Traefik l'exclut par méthode et chemin (`&& !(PathRegexp(…) && Method(…))`). Elle n'est **ni dans le
  document OpenAPI ni dans les mutations GraphQL**. Et le **service lui-même** répond `404` à une requête passée par un
  proxy, reconnue à ce que le proxy ajoute et qu'un appelant extérieur ne peut pas retirer : `Forwarded`,
  `X-Forwarded-For` ou `X-Forwarded-Host` ; c'est ce qui la protège derrière un autre proxy que celui de la pile. Les
  services s'appellent directement, par leur nom (`http://auth:8081/.well-known/jwks.json`), sans ces en-têtes. Une route
  publique et une interne peuvent partager un chemin (méthodes différentes) : seule l'interne est gardée. Ce n'est **pas
  une authentification** : tout ce qui est dans le réseau de la pile peut l'appeler.
- **De la requête au schéma** : `input` est le schéma de requête. Les `{param}` du chemin remplissent le champ du même
  nom (chaîne, booléen, int32 ou int64, obligatoire) ; les autres champs viennent du **corps JSON** (`POST`, `PUT`,
  `PATCH`) ou de la **query string** (`GET`, `DELETE`, champs simples uniquement).
- **En-têtes et cookies** : un champ texte obligatoire (`string` ou `uuid`) d'un schéma `api` peut être lu d'un **en-tête**
  de la requête (`Authorization`, `X-Request-Id`…, quelle que soit la casse) ou d'un **cookie** (percent-décodé, comme le
  génère `Cookie`) plutôt que du corps (`source`, « Lu depuis » dans l'éditeur). La route **écrase toujours** le champ,
  refusé (400) s'il manque, sauf s'il est `lenient` : vide alors : un client ne peut pas faire passer pour un en-tête ce qu'il met dans le corps ou la query
  string. Les règles du champ s'appliquent ensuite. Pour un cookie en double, le premier gagne. Validation : schéma `api`
  (`E_SOURCE_KIND`), texte unique et obligatoire (`E_SOURCE_TYPE`), nom valable (`E_SOURCE_NAME`), pas aussi un paramètre
  du chemin (`E_SOURCE_PARAM`), et `W_SOURCE_UNUSED` quand aucune route ne reçoit directement le schéma.
- **JSON** : les noms de champs sont ceux du schéma, sans conversion (`order_id` reste `order_id`). Un champ `bytes` est du
  **base64** (RFC 4648, avec `=` à l'écriture ; sans `=` accepté à la lecture) et un champ `timestamp` une date
  **RFC 3339** (`2026-11-14T09:30:00Z`, en UTC à l'écriture, n'importe quel décalage à la lecture), dans les requêtes comme
  dans les réponses, listes comprises. Un texte qui n'en est pas est refusé (422 pour un corps, 400 pour une query string).
  Le contrat (`contracts/src/json.rs`, avec ses tests) porte ces conversions ; il n'existe que si un schéma JSON a un tel
  champ. Dans un `GET`, la query string les porte aussi (`?since=2026-11-14T00:00:00Z`).
- **Nom JSON** : `jsonName` sur un champ d'un schéma API = clé de ce champ dans le JSON (camelCase d'un front, mot réservé `type`) ; le champ garde son nom partout ailleurs (étapes, SQL, protobuf). Généré en `#[serde(rename)]` (build.rs des contrats), repris par les contrôles de présence et par OpenAPI ; `E_JSON_NAME` / `E_DUPLICATE_JSON_NAME` à la validation. Pas encore d'édition dans sb-egui (JSON/`sb patch` seulement, préservé à l'édition).
- **Champs obligatoires** : un champ d'un schéma API qui n'est ni `optional` ni `lenient` (« déf. » dans l'éditeur) doit être
  envoyé : absent, la requête est refusée **avant toute étape** par `400 { "error": "champ : is required" }` qui le nomme
  (`company.name`, `lines[2].sku` pour un schéma imbriqué, vérifié élément par élément). Ce qui compte comme « absent » :
  *corps* : la clé n'y est pas, ou vaut `null` ; *query string* : la clé n'y est pas (`?a=` est présent, texte vide) ;
  *en-tête* et *cookie* : le champ lu depuis un en-tête ou un cookie est refusé s'il manque (le message dit lequel) ;
  *chemin* : toujours présent. **Un texte vide est présent** : c'est aux règles (`length` min 1) de le refuser. Une liste
  obligatoire peut être vide, mais doit être envoyée. Un champ `lenient` garde l'ancien comportement : absent, il prend sa
  valeur par défaut (et pour un en-tête ou un cookie, le texte vide). Les routes à corps lisent le JSON en `serde_json::Value`
  pour voir l'absence (un type du contrat ne la distingue pas d'une valeur par défaut) puis le lisent comme le schéma : un
  JSON bien formé mais du mauvais type répond 422, comme avant. Le serveur n'exige plus rien de plus que l'en-tête
  `Content-Type: application/json`, comme avant. **Projets existants** : `SCHEMA_VERSION` passe à 4 et `migrate()` met
  `lenient` sur tous les champs non optionnels des schémas API : un projet enregistré avant ne change pas de
  comportement tant qu'on ne décoche pas « déf. » champ par champ. Les champs créés ensuite sont obligatoires. Les jetons
  des exemples (`Authorization`, `X-Client-Id`…) sont `lenient` : c'est le flow qui répond 401, pas un 400. Chaque
  route générée a un test (`cargo test -p <service>`) qui vérifie que chaque champ obligatoire est nommé quand il manque.
- **Erreurs** : `{ "error": "..." }`. Avec un `code` (étape `fail`, `missing` ou `onConflict` d'un `sql` ; lettres, chiffres, `_`, ex.
  `STOCK_INSUFFISANT`, `E_ERROR_CODE` sinon) le corps devient `{ "error", "code", "message" }` (`error` et `message` portent le même
  texte, `error` reste pour la compatibilité) ; sans `code`, rien ne change. L'étape **Refuser** (`fail`) arrête la route avec un statut d'erreur (400 à 599) et
  un message ; elle compte comme une réponse (pas d'avertissement `W_NO_RESPOND`), et ce que la route avait écrit en
  base ou publié est annulé avec la transaction. `retryAfter` (secondes, un champ ou un littéral) pose l'en-tête
  `Retry-After` et ne va qu'avec 429 et 503 (`E_FAIL_RETRY_AFTER`). Pour un statut 5xx, le message reste dans les
  journaux et le client reçoit un texte générique. Validation : statut d'erreur (`E_FAIL_STATUS`), message non vide
  (`E_FAIL_MESSAGE`), routes seulement (`E_FAIL_OUTSIDE_ROUTE`).
  **Garder une trace du refus** : un `publish` placé avant un `fail` est annulé avec le reste ; l'événement se met dans le
  `publish { topic, payload }` du `fail` lui-même (vérifié comme l'étape *Publier*). Il est validé avant la réponse, **seul** : dans
  la transaction du flux si rien n'a pu y être écrit, sinon dans une autre, ouverte après l'annulation de la première (jamais
  deux connexions à la fois). Ce que le flux avait écrit, publié, mis en cache ou envoyé aux navigateurs reste annulé. Si
  l'événement ne peut pas être enregistré, la route répond l'erreur de la base, pas le refus, comme avec `onFail`.
  **Dire ce qui bloque** : `params` (sur `fail`, `missing` et `onConflict`) nomme des valeurs du flux, en snake_case, et le
  message les reprend par leur nom : `"message": "le document {numero} est déjà en cours", "params": [{ "field": "numero",
  "value": { "kind": "path", "path": "doc.number" } }]` répond `{ "error", "code", "message", "params": { "numero": "F-12" } }`.
  Ce sont des valeurs simples (texte, nombre, oui/non, uuid ; `E_PLAIN_FIELD`, `E_PLAIN_VALUE`), une opération comprise ; une
  valeur optionnelle absente vaut `null`, et ne va pas dans le message. `missing` et `onConflict` lisent ce que le flux sait
  avant l'étape. `E_FAIL_PARAMS` refuse un nom que `params` ne donne pas (`{{` et `}}` pour une accolade). Sans `params`, le
  message part tel quel, accolades comprises : `W_FAIL_MESSAGE_FIXED` prévient quand il cite une valeur du flux. Un 5xx
  n'envoie pas `params` (son message, valeurs comprises, va dans les journaux). L'OpenAPI nomme les valeurs de chaque réponse
  et ajoute `params` au schéma d'erreur du service. Dans une étape *Code Rust*, on choisit le statut avec
  `return Err(eda_runtime::http::HttpError::not_found("...").into())` ; toute autre erreur donne un 500 dont le détail
  reste dans les journaux.
- **Réponse** : l'étape *Répondre* d'une route peut choisir son **statut** de succès (200, 201 ou 202, sinon celui de la
  route, `E_RESPOND_STATUS`), poser des **en-têtes** libres et des **cookies**. Un cookie est sûr par défaut : `HttpOnly`, `Secure`, `SameSite=Lax`,
  `Path=/` ; chaque attribut se relâche à part, et `SameSite=None` exige `Secure` (`E_COOKIE_SAMESITE`). `maxAgeSecs` donne
  la durée (`0` supprime le cookie, absent : cookie de session). La valeur est du texte, encodée en pourcentage côté
  runtime : un `;` dans une valeur ne peut pas ajouter d'attribut. Le flow d'une route qui pose un statut ou des cookies
  renvoie un `eda_runtime::http::Reply` ; les autres gardent leur forme. Validation : `E_COOKIE_NAME`,
  `E_COOKIE_DUPLICATE`, `E_COOKIE_PATH` ; statut et cookies sont refusés hors d'une route (`E_RESPOND_ROUTE_ONLY`).
- **En-têtes de réponse** (`headers` de *Répondre* : un nom et une valeur lue du flow, texte) : `Cache-Control`, `Location`,
  `ETag`, `X-Total-Count`… Le nom est un *token* HTTP (`E_HEADER_NAME`) ; sont refusés (`E_HEADER_RESERVED`, sans
  distinction de casse) ce que le runtime ou une autre étape pose déjà : `Set-Cookie` (ce sont les cookies),
  `Content-Type`, `Content-Length`, `Content-Encoding`, `Retry-After` (l'étape *Refuser*), `Vary`, `Date`, `Host`, les
  en-têtes de connexion (`Connection`, `Transfer-Encoding`, `Upgrade`, `Keep-Alive`, `TE`, `Trailer`) et tout
  `Access-Control-*` (la couche CORS) ; un nom une fois (`E_HEADER_DUPLICATE`). Une valeur littérale ne peut contenir que de
  l'ASCII visible et des espaces au milieu (`E_HEADER_VALUE`) : aucun saut de ligne ne peut finir l'en-tête. Une valeur
  *calculée* (un champ de la requête, par exemple) est vérifiée à l'exécution par `eda_runtime::http::header_value_ok` : si
  elle ne passe pas, c'est un défaut du flow, pas du client, donc un 500 (détail dans les journaux) et jamais un en-tête
  coupé en deux. Seulement dans une route (`E_HEADER_OUTSIDE_ROUTE`) ; une route qui en pose renvoie un `Reply`.
- **CSV** (RFC 4180) : une route peut répondre ou lire du CSV au lieu du JSON, par deux options de la route, `responseFormat`
  et `bodyFormat` (`"json"` par défaut, absentes du fichier tant qu'elles valent `json` : un projet existant s'ouvre inchangé).
  - **Export** (`responseFormat: "csv"`) : la réponse a `Content-Type: text/csv; charset=utf-8`. Le schéma de réponse n'a
    qu'**un champ liste** d'un schéma à plat (champs simples, ni liste ni schéma imbriqué) : la première ligne porte les clés
    JSON de l'élément dans l'ordre du schéma, puis une ligne par élément, lignes terminées par CRLF, une cellule qui contient
    `,`, `"` ou un saut de ligne est entre guillemets (`"` doublé). Pour choisir les colonnes, on fait `select` *into* un schéma
    qui n'a que celles-là. Le flux de la route répond comme d'habitude avec *Répondre* (la liste est le champ du schéma) ; il
    peut poser `Content-Disposition` par les en-têtes de *Répondre*. Statut 204 refusé.
  - **Import** (`bodyFormat: "csv"`, `POST`/`PUT`/`PATCH`) : le corps est du texte (5 Mo au plus, `413` au-delà), la première
    ligne nomme les colonnes (dans n'importe quel ordre, colonnes en trop ignorées, BOM ignoré). Le schéma de requête a **un
    champ liste** d'un schéma à plat ; ses autres champs viennent du chemin ou d'un en-tête, ou sont `optional`/`lenient`.
    Chaque cellule est lue selon le type de sa colonne (`int32`, `int64`, `float`, `double`, `bool` : `true`/`false`/`1`/`0` ;
    le reste est du texte que le schéma relit ensuite : `timestamp` RFC 3339, `uuid`, `bytes` en base64). Une cellule vide est
    refusée si le champ est obligatoire (sauf un texte : vide mais présent), absente sinon. **Toutes les lignes refusées sont
    rapportées d'un coup** (50 au plus) : `400 { "error": "csv: line 3: seuil : not a whole number; line 7: ..." }`. La requête
    lue passe alors par les mêmes contrôles qu'un corps JSON (champs obligatoires, règles) puis le flux : `forEach` sur la
    liste et `sql insert` dans la transaction de la route, donc **tout ou rien** (une ligne refusée par le flux — *Refuser*
    dans la boucle — annule les autres).
  - **Import partiel** : `csvMode: "partial"` (défaut `allOrNothing`, omis du JSON : pas de migration). Les lignes refusées à
    la lecture (nombre de cellules, cellule du mauvais type) ne refusent plus le fichier : les lignes valides passent au flux
    et les autres sont rendues dans le champ liste `rejected` de la réponse, rempli par le runtime (`{ line, column, message }`,
    50 au plus ; `column` vide si c'est la ligne entière). Le schéma de réponse doit porter ce champ (`E_CSV_MODE`). Un en-tête
    faux ou un CSV mal formé (guillemet) refuse toujours le fichier ; les règles du schéma restent celles du corps entier.
  - Validation : `E_CSV_RESPONSE` (204, pas une seule liste, élément pas à plat, autre champ dans la réponse), `E_CSV_BODY`
    (méthode sans corps, pas une seule liste, champ obligatoire hors de la liste, webhook signé). OpenAPI : `text/csv`, avec les colonnes
    dans la description. Le module `runtime/src/csv.rs` porte l'écriture et la lecture, avec ses tests.
  - Limites : le corps est lu en entier en mémoire (pas de flux) ; un fichier avec une ligne refusée est refusé en entier
    sauf en `csvMode: "partial"` ; séparateur `,` seulement ; le texte qui commence par `=`, `+`, `-` ou `@`
    est écrit tel quel (un tableur peut le lire comme une formule) ; pas d'encodage autre qu'UTF-8.
- **Spécification OpenAPI** : chaque service qui a des routes écrit `services/<nom>/openapi.json`, un document **OpenAPI 3.1**
  dérivé du même modèle que les handlers (`sb-codegen/src/openapi.rs`), visible dans l'onglet « Code généré » comme les
  autres fichiers. Une opération par route : `operationId` (le nom de la route), les **paramètres** (chemin ; query string
  d'un `GET`/`DELETE` ; champs lus depuis un en-tête (`in: header`) ou un cookie (`in: cookie`), avec leur caractère obligatoire),
  le **corps** (`application/json`, sans les champs du chemin ni ceux des en-têtes), les **schémas** (types JSON ci-dessus :
  `bytes` = `contentEncoding: base64`, `timestamp` = `format: date-time`, `uuid` = `format: uuid`, liste, schéma imbriqué par
  `$ref`, `optional` = `null` accepté) et les **règles** en contraintes (`length` = `minLength`/`maxLength`, `email` =
  `format: email`, `siren`, `siret`, `vatNumber`, `gtin` et `pattern` = `pattern`, `date` = `format: date`, `oneOf` = `enum`, `range` = `minimum`, `maximum`
  et leurs formes exclues ; les fuseaux et `maxDecimals` sont seulement décrits). Les **réponses** : le statut de succès (celui de la route et ceux que choisit un *Répondre*) avec les
  en-têtes posés (`Set-Cookie` pour les cookies, les en-têtes libres) ; puis les erreurs : 400 (requête refusée), 422 (corps illisible
  comme le schéma), 500, et ce que choisissent les étapes : le statut de *Refuser*, 429 avec `Retry-After` pour *Limiter le
  débit*, 401 pour les signatures, jetons et codes, 404 (ou le statut `missing`) d'un SQL qui attend une ligne, 409 (ou les réponses `onConflict`) d'une écriture qui peut violer une contrainte, 400/401 des
  étapes de mot de passe et de passkey, 503 avec `Retry-After` pour *callRpc*. Les erreurs sont `{ "error": "..." }` (`ErrorBody`). Ne sont **pas** décrits : les
  statuts qu'un bloc *Code Rust* choisirait avec `HttpError`, l'authentification en tant que schéma de sécurité (un jeton
  lu d'un en-tête est un paramètre), les erreurs d'une API appelée. Un message d'une réponse dont un champ objet n'est pas
  rempli renvoie `null` à cet endroit, ce que le schéma n'exprime pas.
  **Servi par le service** : dans l'inspecteur du projet (rien de sélectionné), « Spécification OpenAPI » : coché, chaque
  service répond `GET <chemin>` (`/openapi.json` par défaut) avec son document, sans authentification, embarqué dans le
  binaire (`include_str!`). Le chemin est validé (`E_OPENAPI_PATH` : forme, et pas celui d'une route `GET`). Le document est
  écrit à l'export même quand il n'est pas servi.
- **Limiter le débit** : l'étape `rateLimit` compte chaque essai sous une **clé** (un texte : l'e-mail, une adresse, ou un
  littéral pour tout le monde) et, au-delà de `max` essais dans les `windowSecs` dernières secondes (1 à 86 400), répond
  `429` avec `Retry-After` (secondes à attendre). Fenêtre glissante, une par étape et par clé ; un essai refusé n'est pas
  compté. Par défaut le compte vit **en mémoire de chaque instance** : avec plusieurs réplicas la limite réelle est multipliée
  d'autant. Les clés inactives sont oubliées toutes les minutes.
  Avec l'option **`shared`**, le compte vit dans le magasin clé-valeur du projet (DragonflyDB, Valkey ou Redis 5+ :
  `DRAGONFLY_URL`, celui de `publishLive`) et la limite est la même quel que soit le nombre de réplicas. C'est la même fenêtre
  glissante, comptée par un script Lua que le serveur exécute sans interruption (oublier les essais sortis de la fenêtre,
  refuser sans compter quand `max` y sont, sinon compter celui-ci) ; l'horloge est celle du serveur, donc les réplicas
  ne peuvent pas être en désaccord. Une entrée par essai de la fenêtre : `max` ne dépasse pas 10 000 (`E_RATE_LIMIT_SHARED_MAX`).
  Le magasin est un confort, pas une dépendance : s'il est injoignable ou ne répond pas en 250 ms, l'étape compte en mémoire
  comme sans l'option, l'écrit dans le journal et ne l'interroge plus pendant 5 s ; une requête n'est jamais refusée parce que
  le magasin est tombé (pendant ce temps, la limite redevient « par instance »). Le service ne démarre pas en production sans
  `DRAGONFLY_URL`. Le générateur ajoute DragonflyDB à la pile (`docker-compose.yml`, onglet Infra) pour tout projet qui a une étape
  partagée, même sans service temps réel.
  Routes seulement (`E_RATE_LIMIT_OUTSIDE_ROUTE`), `E_RATE_LIMIT_MAX`, `E_RATE_LIMIT_WINDOW`.
- **Cache** : quatre étapes gardent des objets d'un schéma d'API dans le même magasin clé-valeur (`DRAGONFLY_URL`), pour qu'une
  lecture redemandée sans cesse (`GET /me`) n'interroge pas la base à chaque fois. Dans tous les handlers (routes, RPC, consumers,
  tâches). Une clé est un texte (`me:{claims.sub}`, jamais vide : `E_CACHE_KEY`), rangée sous `cache:<clé>`.
  - `cacheGet { key, schema, bind, foundBind }` lit tout de suite : `bind` reçoit l'objet et `foundBind` (un `bool`) s'il y était ;
    sinon `bind` est le schéma vide et le flux lit la base (une branche sur `foundBind`). Absent, expiré, illisible (le schéma a
    changé entre deux déploiements) ou serveur qui ne répond pas en 250 ms : non trouvé. Après un échec, les lectures laissent le
    serveur tranquille 5 s.
  - `cacheSet { key, schema, value, ttlMs }` garde `value`, **une variable** du schéma (une ligne lue `into` lui ;
    `E_CACHE_VALUE`), et remplace ce qu'il y avait. **Toute entrée expire** : `ttlMs` est de plus de 0 ms et de moins d'un mois,
    30 jours (`CACHE_TTL_MAX_MS` = 2 592 000 000 ms exclus ; `E_CACHE_TTL`).
  - `cacheUpdate { key, schema, fields }` ne change que les champs donnés (après un `PATCH` qui a changé le nom : le nom), garde
    les autres et l'expiration ; une entrée absente (expirée, purgée) n'est pas recréée à moitié, la lecture suivante la reprend en
    base (`E_CACHE_FIELDS` sans champ).
  - `cacheDelete { key }` purge (invalidation) : la lecture suivante reprend la base.

  Un objet est un hash : une entrée par champ du schéma, sa valeur le JSON du champ (celui de la réponse, noms JSON compris).
  C'est ce qui permet à `cacheUpdate` un `HSET` de quelques champs, dans un script atomique qui n'écrit que si la clé existe, sans
  bibliothèque JSON côté serveur (qui arrondirait les `int64`). Les écritures **attendent le commit** (comme `publishLive`) et
  partent en un aller-retour atomique (`MULTI`) : un run qui échoue n'écrit rien, et le cache ne tient jamais une modification que
  la base n'a pas. Elles sont au mieux : une écriture qui ne part pas est journalisée, la requête réussit. Le schéma est un schéma
  d'API avec au moins un champ (`E_CACHE_SCHEMA`) ; `bind` et `foundBind` sont deux variables (`E_CACHE_BIND`). Le service ne
  démarre pas en production sans `DRAGONFLY_URL`, et DragonflyDB entre dans la pile dès qu'un service a une étape de cache.
  **Une lecture ne défait pas une purge.** Un `GET` lit la ligne, un `PATCH` valide et purge, puis le `GET` garde la ligne lue :
  l'objet périmé vivrait jusqu'à son expiration. Chaque écriture d'une entrée pose donc une **marque** à côté d'elle
  (`cachev:<clé>`, une valeur au hasard gardée 2 min). Dans un handler qui a un `cacheGet` et un `cacheSet`, la lecture prend la
  marque avec l'entrée, dans le même aller-retour (`Reads::get`), et l'écriture passe par un script atomique qui ne garde l'objet
  que si la marque est encore celle-là. Au-delà de 100 s, ou si la lecture avait échoué, l'objet n'est pas gardé : le flux ne peut
  pas savoir. Deux formes, choisies par le générateur : avant la première écriture du handler, `fill` (l'objet cède la place, ce
  qui est en cache reste : des requêtes qui manquent ensemble ne se purgent pas l'une l'autre) ; après une écriture, `replace`
  (l'entrée est purgée quand l'objet ne peut pas être gardé, car ce qui est là peut être plus ancien que l'écriture).
  Limites : une purge qui n'a pas pu partir laisse l'objet jusqu'à son expiration, et un `cacheSet` sans `cacheGet` avant lui dans
  le même handler écrit sans rien vérifier. La durée de vie reste le plus long qu'un lecteur puisse voir un objet ancien. Pendant
  un déploiement, une instance de l'ancienne version purge sans poser de marque. Un succès du cache répond sans ouvrir de
  transaction (voir « Persistance et outbox »).
- **Recherche plein texte (Meilisearch)** : un service déclare ses index dans `searchIndexes`, chacun
  `{ name, schema, key, searchable, filterable, sortable }` : le schéma d'API d'un document, le champ qui l'identifie (texte,
  uuid ou entier, jamais optionnel), les champs cherchés (du plus important au moins important ; vide : tous), ceux qu'une
  recherche peut filtrer et ceux par lesquels elle peut trier. Trois étapes les nomment, dans tous les handlers :
  - `searchPut { index, value }` garde un document (un objet du schéma) ; celui de même clé est remplacé ;
  - `searchDelete { index, document }` retire le document de cette clé ;
  - `searchQuery { index, query, filters, sort, descending, limit, offset, bind, totalBind }` cherche : `bind` reçoit la liste
    des documents (le meilleur d'abord, fautes de frappe tolérées, ou triés par `sort`), `totalBind` (un `int64`) le nombre de
    documents qui correspondent, tel que Meilisearch l'estime. `filters` compare des champs `filterable` à des valeurs
    (égalité, toutes vraies) : une valeur ne peut pas changer le sens du filtre. `limit` vaut 20 par défaut, 100 au plus.
    Filtrez toujours sur le locataire : un index est partagé par tous.

  Les écritures passent par une file : `searchPut` et `searchDelete` écrivent une ligne de la table `search_queue` (réservée)
  dans la transaction du handler, et une tâche du service les envoie à Meilisearch après le commit, dans l'ordre, par lots.
  Un handler qui échoue n'indexe donc rien, et Meilisearch absent ne fait que retarder l'envoi (un document refusé pour de
  bon, 400 ou 413, est journalisé et écarté). Un seul réplica relaie à la fois (verrou consultatif) ; la livraison est « au
  moins une fois », sans effet puisqu'un document remplace celui de même clé. La recherche, elle, est vue un court instant
  après l'écriture. Au démarrage, puis après chaque panne, la tâche crée les index et leur donne leurs champs : un
  Meilisearch revenu vide est reconfiguré, mais ses documents sont à réindexer par le projet (une tâche qui relit la table
  et fait un `searchPut` par ligne). `searchQuery` interroge Meilisearch directement, sans transaction : injoignable, la
  route répond 503 `RECHERCHE_INDISPONIBLE` avec `Retry-After`.
  Environnement : `MEILI_URL` (défaut `http://localhost:7700`, exigée en production), `MEILI_MASTER_KEY` ou `MEILI_API_KEY`
  (la clé, si le serveur en a une), `MEILI_INDEX_PREFIX` (devant le nom de chaque index : plusieurs environnements sur un
  même serveur). Le générateur ajoute Meilisearch à la pile (`docker-compose.yml`, et la pile des pods) pour tout projet
  qui a une de ces étapes. Codes : `E_SEARCH_INDEX_NAME`, `E_SEARCH_SCHEMA`, `E_SEARCH_KEY`, `E_SEARCH_FIELD`,
  `E_SEARCH_INDEX`, `E_SEARCH_FILTER`, `E_SEARCH_SORT`. L'exemple complet (`sb showcase`) a un catalogue : `PUT /catalog`
  et `GET /catalog/search`.
- **Compter une consommation et poser un quota** : les étapes `meter` et `checkQuota` comptent un usage par locataire et par
  période, dans la base du service. Chaque usage est une ligne de `usage_events` (`meter`, `tenant`, `amount`, `idempotency_key`,
  `occurred_at`), écrite **dans la transaction du handler** : l'usage et ce qu'il paie sont validés ensemble ou pas du tout. Une
  vue `usage_daily` additionne par compteur, locataire et jour (UTC) pour un tableau de bord ou une facture ; les lignes sont
  gardées, ce sont elles qu'une facture se vérifie contre. Les deux tables sont créées avec le schéma, seulement dans le service
  qui a l'une des deux étapes, et leurs noms sont réservés (`E_TABLE_RESERVED`).
  - `meter { key, tenant, amount, idempotencyKey? }` : `key` est le compteur (`api_calls`, `seats`, `storage.mb` : minuscules,
    chiffres, `_.-`, 64 caractères au plus, `E_METER_NAME`), `tenant` un texte, `amount` un entier (`int64`). Un montant négatif
    rend des unités (un siège libéré). Avec `idempotencyKey`, un second usage de même clé (pour ce compteur et ce locataire) est
    ignoré : une requête rejouée ou un événement relivré compte une fois. Partout où il y a une transaction.
  - `checkQuota { key, tenant, limit, period, wanted?, bind? }` : refuse en `429` avec `Retry-After` (les secondes jusqu'à la fin
    de la période ; rien pour `forever`) quand l'usage de la période plus `wanted` (1 par défaut) dépasserait `limit` (un
    entier : un littéral, ou une valeur lue par le flux, ce qui lie le plafond à l'offre). `period` : `hour`, `day`, `month`
    (défaut), `year` (périodes calendaires en UTC) ou `forever` (tout depuis le premier usage : un stock, des sièges, du
    stockage). `bind` reçoit ce qu'il reste après la requête (`int64`). Routes seulement (`E_QUOTA_OUTSIDE_ROUTE`).
  - Le quota est lu **dans les lignes**, pas dans un compteur à côté : les deux ne peuvent pas diverger. Le contrôle prend un
    verrou consultatif (`pg_advisory_xact_lock`) sur le couple compteur-locataire, tenu jusqu'à la fin de la transaction : deux
    requêtes d'un même locataire ne peuvent pas prendre la dernière unité, la seconde attend la première puis voit son usage.
    D'où la règle : **`checkQuota` puis `meter` dans la même route**.
  - Limites : OpenMeter (la référence) agrège dans ClickHouse ; ici PostgreSQL, ce qui tient la facturation d'un produit, pas
    des milliards d'événements. Pas d'archivage ni de purge des lignes, pas de remise à zéro anticipée d'un compteur (poser un
    `meter` négatif), pas de droit « par fonctionnalité » (`entitlements`) autre que le plafond.
- **Défi anti-robots** : un défi de **preuve de travail** à la manière d'[ALTCHA](https://altcha.org), sans service tiers ni
  suivi, contre l'inscription et les formulaires automatisés que `rateLimit` ne suffit pas à arrêter. Deux morceaux :
  - **Le service remet un défi** : `challenge { path, keyEnv, maxNumber, ttlSecs }` sur le service (par défaut `/challenge`,
    `CHALLENGE_HMAC_KEY`, 1 000 000, 300 s). Le service répond `GET <path>` (sans authentification, `Cache-Control: no-store`) avec
    `{ algorithm: "SHA-256", challenge, maxnumber, salt, signature }`, ce que lit le widget ALTCHA : `salt` est un aléa suivi de
    `?expires=<unix>&`, `challenge` le SHA-256 du sel suivi d'un nombre secret tiré dans `0..=maxnumber` (que le widget retrouve
    en les essayant tous), `signature` le HMAC-SHA256 du `challenge` sous la clé. Le chemin est servi par l'API HTTP du service
    (le proxy de l'infra l'y envoie), décrit dans son document OpenAPI. Validé : `E_CHALLENGE_PATH` (forme, pas celui d'une route
    `GET` ni du document OpenAPI), `E_CHALLENGE_KEY_ENV`, `E_CHALLENGE_WORK` (1 à 10 000 000), `E_CHALLENGE_TTL` (10 s à 24 h),
    `E_CHALLENGE_NO_HTTP` (un service sans route ne sert pas d'HTTP). Au démarrage le service ne tourne pas sans clé en
    production (16 caractères au moins) ; hors production, une clé de développement, dite dans le journal.
  - **La route vérifie** : `verifyChallenge { payload }`, **première étape** du formulaire, lit ce que le widget envoie (un texte :
    le base64 d'un JSON `{ algorithm, challenge, number, salt, signature }`) et refuse en `400` (« le défi est absent, faux,
    expiré ou déjà utilisé » ; la raison exacte reste dans le journal). Dans l'ordre : l'algorithme est `SHA-256` et le nombre dans
    l'intervalle demandé ; la signature est celle du `challenge` (un défi que **ce** service a fait, n'importe quel réplica : la clé
    est partagée ; comparaison à temps constant) ; le hash du sel et du nombre est le `challenge` (le travail est fait) ;
    l'expiration, portée par le sel donc couverte par le hash, n'est pas passée ; la solution n'a pas servi. Une solution **vaut un
    formulaire** : sa signature est inscrite dans `challenge_uses` (créée avec le schéma, nom réservé : `E_TABLE_RESERVED`) **dans
    la transaction du handler**, donc pour tous les réplicas à la fois, et si le handler échoue après, l'inscription est annulée
    avec le reste et le visiteur peut renvoyer la même solution. Les lignes des défis expirés sont balayées au passage (quelques
    requêtes sur cent), sans tâche planifiée. Routes seulement (`E_CHALLENGE_OUTSIDE_ROUTE`), service qui sert un défi
    (`E_CHALLENGE_NOT_SERVED`).
  - Interopérable avec ALTCHA dans les deux sens (vérifié contre la bibliothèque `altcha-lib-rs`, Apache-2.0 d'après son `Cargo.toml` : elle accepte
    nos défis et nous acceptons les siens) ; le code est écrit d'après le protocole et ne reprend rien d'elle. Seul `SHA-256` est
    accepté. Limites : une preuve de travail ralentit un robot, elle ne l'arrête pas ; elle n'est pas une preuve d'humanité (ni
    reconnaissance de comportement, ni réputation d'adresse) et se règle par `maxNumber` contre le temps passé par un visiteur sur
    un téléphone. Elle s'ajoute à `rateLimit` (par adresse, par compte), elle ne le remplace pas.
- **Robustesse d'un mot de passe** : l'étape `passwordStrength { password, minScore, inputs, refuseBreached, minLength, maxLength, code, bind }` (`minLength`/`maxLength` : caractères sans trim, vérifiés avant le score, 400 avec `code`, `MOT_DE_PASSE_INVALIDE` par défaut pour une longueur ; les autres refus n'ont de code que si `code` est posé) juge un
  mot de passe **avant** `hashPassword`. Elle estime la facilité à le deviner avec [zxcvbn](https://github.com/shssoichiro/zxcvbn-rs)
  (MIT) : dictionnaires et mots de passe courants, prénoms, suites de touches, dates, répétitions, substitutions « l33t », et les
  `inputs` du compte (l'e-mail, le nom : chacun compte, ainsi que chacun de ses mots de trois caractères ou plus, car
  l'estimateur ne reconnaît un texte que comme mot entier). Le score va de 0 à 4 ; en dessous de `minScore` (3 par défaut,
  `E_PASSWORD_SCORE` au-delà de 4) la route répond `400 { "error": "password: too easy to guess (<raison>)" }`. Seuls les 100
  premiers caractères sont jugés (l'estimateur est quadratique). L'estimation tourne sur le pool bloquant, comme le hachage.
  `bind` reçoit le score (`int32`). Avec `refuseBreached`, la présence dans une fuite connue est vérifiée **par plage**
  (Pwned Passwords) : le SHA-1 est calculé sur place, **seuls cinq caractères** en sortent (`Add-Padding: true`, pas de
  redirection), la comparaison se fait sur place ; l'adresse est `PWNED_PASSWORDS_URL` (un miroir peut être nommé). Si l'API ne
  répond pas en 3 s, le mot de passe **passe** (et le journal le dit) : on n'arrête pas les inscriptions parce qu'un autre
  service est tombé. Routes seulement (`E_PASSWORD_OUTSIDE_ROUTE`). Limite : la vérification de fuite sort du réseau du projet.
  Dans un projet qui nomme les champs refusés (voir « Règles de champ »), le refus a leur forme, dans la langue du projet : `path`
  est le champ de la requête lu par l'étape (`new_password` ; `password` si la valeur n'en est pas un), `rule` vaut `length`
  (`params` : `min` ou `max`) ou `passwordStrength` avec une raison stable dans `params.reason` : `top10`, `top100`, `common`,
  `similarToCommon`, `keyboardRow`, `keyboardPattern`, `repeatedCharacter`, `repeatedPattern`, `sequence`, `recentYear`, `date`,
  `singleWord`, `singleName`, `commonName`, `guessable` (rien de particulier), `breached` (fuite connue). Le `code` est celui de
  l'étape, sinon `MOT_DE_PASSE_INVALIDE` pour une longueur et `CHAMP_INVALIDE` pour le reste.
- **Déconnexion** : `refreshRevoke { token, subject? }` révoque la famille du jeton présenté (même table). Idempotent : jeton vide,
  inconnu, expiré, déjà révoqué ou d'un autre `subject` ne change rien et n'est pas une erreur.
- **Jetons de rafraîchissement** : `refreshRotate { token?, subject?, ttlSecs, bind, subjectBind?, onReplay? }` (routes seulement,
  table `refresh_tokens`, nom réservé). Sans `token`, ouvre une famille pour `subject` (à la connexion) et `bind` reçoit le premier
  jeton ; avec `token`, le tourne : il est dépensé, `bind` reçoit le suivant de la même famille et `subjectBind` le sujet (pour
  signer le nouvel accès). Seul le SHA-256 est stocké ; jeton inconnu, expiré ou de famille révoquée = 401 identique. Un jeton
  **déjà dépensé** (copié, volé) révoque toute la famille, **commit avant la réponse** (un refus normal annulerait la
  révocation), puis `onReplay { publish?, fail? }` (comme `onFail`, `subjectBind` lisible dans le `publish`) ou le 401. Les
  verrous de ligne (`FOR UPDATE`) font que deux requêtes avec le même jeton ne sont pas toutes deux les premières. Limites : pas
  d'étape « révoquer une famille » (déconnexion) ; `validate` : `E_REFRESH_SUBJECT`, `E_REFRESH_BIND`, `E_REFRESH_REPLAY`,
  `E_REFRESH_TTL`, `E_REFRESH_OUTSIDE_ROUTE`.
- **Clés d'API** : pour un client qui est une machine, pas une personne. Trois étapes, dans la base du service (table `api_keys`,
  créée avec le schéma, nom réservé : `E_TABLE_RESERVED`), **dans la transaction du handler**.
  - `apiKeyCreate { owner, name, scopes, expiresInSecs?, bind, keyIdBind? }` émet `sbk_<id>_<secret>` : un préfixe lisible (un
    scanner de secrets reconnaît une clé qui fuit), l'**id** (16 caractères hexadécimaux : ce que les listes et la révocation
    nomment, pas un secret) et le **secret** (256 bits aléatoires). **Seul le SHA-256 du secret est stocké** (assez aléatoire pour
    se passer d'un hachage lent) : la table, si elle fuit, ne donne aucune clé. `bind` reçoit la clé entière, **qu'on ne
    retrouve plus** : elle est montrée une fois, dans la réponse. `owner` (société, compte) est ce pour quoi la route agit ensuite ;
    `scopes` ce que la clé peut faire (`orders:read` : minuscules, chiffres, `_.:-`, `E_API_KEY_SCOPE`) ; `expiresInSecs` (`int64`
    strictement positif, sinon 400) la validité.
  - `apiKeyVerify { key, scope?, bind, keyIdBind? }`, **première étape** d'une route machine, lit la clé (le champ de la requête la
    prend dans un en-tête, `X-API-Key` ou `Authorization` : un `Bearer ` est retiré). Une clé absente, mal formée, inconnue,
    fausse, révoquée ou expirée donne **le même 401** (la raison reste dans le journal) ; le secret est comparé en temps
    constant et un id inconnu coûte autant qu'un secret faux ; une bonne clé sans la `scope` demandée donne un 403. `bind`
    reçoit le propriétaire. La date du dernier usage est écrite au plus **une fois par minute** et par clé.
  - `apiKeyRevoke { keyId, owner? }` révoque, définitivement. Un 404, le même, pour une clé inconnue, déjà révoquée ou, avec
    `owner`, d'un autre propriétaire : une société révoque ses clés et pas celles des autres. **Rotation** : émettre la nouvelle
    clé, puis révoquer l'ancienne.
  - `apiKeyVerify` et `apiKeyRevoke` : routes seulement (`E_API_KEY_OUTSIDE_ROUTE`). Limites : pas d'étape « lister » (la table
    n'est pas une table du modèle, les étapes `sql` ne la voient pas : à garder si on veut afficher les clés d'une société), pas
    de limite de débit propre à une clé (utiliser `rateLimit` ou `checkQuota` avec le propriétaire en clé).
- **Compression des réponses HTTP** : réglage `compression` du service (faux par défaut, absent du fichier du projet tant qu'il
  l'est). Les réponses de l'API HTTP sont compressées en **gzip, brotli ou zstd**, celui que préfère l'`Accept-Encoding` du client
  (`Vary` prévient les caches) : le JSON en pèse une fraction. Posé par `tower-http` (MIT) : `CompressionLayer` avec le
  prédicat par défaut (jamais un flux `text/event-stream`, un message gRPC ni une image, déjà compressée) **et** une taille d'au
  moins 256 octets (en dessous, l'en-tête coûte plus que le gain). La couche est posée **après** celle de CORS, dont les en-têtes
  restent sur la réponse compressée. Seul le service qui la demande compile les codecs (`compression-full`, dont zstd, qui
  compile du C). Sans effet, avec un avertissement (`W_COMPRESSION_UNUSED`), pour un service sans route ou prêt à l'emploi (mail,
  temps réel). Le flux du service temps réel n'est jamais compressé.
- **Nettoyage de HTML** : l'opération d'expression `sanitizeHtml(texte)` rend le HTML saisi par un utilisateur sûr à stocker et à
  réafficher (ou à mettre dans un mail), avec [Ammonia](https://github.com/rust-ammonia/ammonia) (MIT ou Apache-2.0) et ses
  règles par défaut : une **liste blanche**, pas une liste de ce qui est interdit, donc une balise inconnue disparaît. Les
  scripts, styles, cadres, formulaires, objets et `svg` sont retirés, ainsi que tout attribut qui exécute du code (`onclick`,
  `onerror`…) ou qui n'est pas sur la liste ; les liens et les images ne gardent qu'une adresse `http`, `https`, `mailto`… (jamais
  `javascript:` ni `data:`) ; chaque lien reçoit `rel="noopener noreferrer"` et perd son `target`. Reste la mise en forme d'un
  éditeur de texte : paragraphes, emphases, listes, titres, citations, code, tableaux, liens, images. Idempotent (nettoyer du
  HTML propre ne change rien). Un texte en entrée, un texte en sortie (`int64` ou nombre refusé : `E_TYPE_MISMATCH`). **Il rend le
  HTML sûr comme contenu d'un élément** : placé dans un attribut, un script ou un style d'une autre page, il ne l'est pas. Seul
  le service qui l'utilise compile l'analyseur HTML (feature `html`). Pas de liste blanche réglable pour l'instant.
- **Disjoncteur et cloison** : options `circuit` et `maxConcurrent` des étapes `httpCall` et `callRpc`, pour qu'un service lent ou
  tombé n'entraîne pas ceux qui l'appellent. Modèle de [Resilience4j](https://resilience4j.readme.io) (Apache-2.0), écrit en
  Rust sans en reprendre de code.
  - `circuit { failures, windowSecs, openSecs }` (5, 30, 30 par défaut ; `E_CIRCUIT_FAILURES` 1 à 1000, `E_CIRCUIT_WINDOW` et
    `E_CIRCUIT_OPEN` 1 s à 1 h). **Fermé** : les appels passent, leurs échecs sont comptés ; `failures` échecs dans les `windowSecs`
    dernières secondes (fenêtre **glissante** : un succès n'efface rien) l'**ouvrent**. **Ouvert** : pendant `openSecs`, tout appel
    est refusé sans être fait (on ne martèle pas un service qui se relève, et l'appelant n'attend pas un délai d'attente).
    **Semi-ouvert** ensuite : **un seul** appel essaie (les autres sont refusés pendant ce temps) ; réussi, le circuit se ferme,
    raté, il se rouvre pour `openSecs`. Un appel abandonné sans verdict (le futur est annulé) rend l'essai : un circuit ne reste
    jamais bloqué en semi-ouvert. Est un **échec** ce qui dit que la dépendance va mal : délai dépassé, pas de réponse, `429`,
    `5xx` ; pour gRPC `unavailable`, `deadline exceeded`, `internal`, `unknown`, `resource exhausted` ; un `4xx` est le fait
    de l'appelant, de même qu'un appel faux en soi (valeur non envoyable, réglage manquant). Pour `httpCall` le verdict est
    porté sur l'appel entier, reprises comprises.
  - `maxConcurrent` (1 à 10 000, `E_MAX_CONCURRENT`) : au plus autant d'appels de **l'étape** en même temps ; le suivant est
    **refusé tout de suite**, pas mis en file derrière un service lent (une file ne ferait que déplacer l'attente en retenant les
    ressources de l'appelant). Un appel refusé par le circuit ne prend pas de place ; une place refusée rend l'essai au circuit.
  - **Ce que voit le flux** : pour `httpCall`, un appel refusé est un appel **sans réponse** (statut `0`), donc `onError` décide :
    `fail` répond `errorStatus`, `continue` laisse le flux lire le statut. Pour `callRpc`, un refus est un `503` avec
    `Retry-After` (le temps avant le prochain essai), qui devient un échec du consumer (donc une reprise, puis la DLQ) hors route.
  - **Service appelé arrêté** (`callRpc`, avec ou sans circuit) : un appel qui n'atteint pas le service (gRPC `unavailable`) est
    un `503` avec `Retry-After: 5` et le code `SERVICE_INDISPONIBLE`, le même que pour un refus du circuit ou de la cloison ; le
    détail reste dans le journal.
  - **Écriture refusée par la base du service appelé** : son RPC rend `already exists` (valeur unique déjà prise) ou `failed
    precondition` (clé étrangère), sans rien de la base, et la route qui l'appelle répond le même **409** que pour sa propre base
    (`DEJA_UTILISE`, `REFERENCE_EN_CONFLIT`), aussi à travers plusieurs services ; `openapi.json` le dit. Le service appelé va bien :
    le circuit ne compte pas ce refus. Dans un consumer, c'est un événement **refusé** (trois essais, puis la DLQ), comme une
    contrainte de sa propre base. Les deux services doivent être réexportés. Toute autre erreur du service appelé reste un `500`.
  - **Appels en chaîne** (A appelle B, dont le RPC appelle C) : quand B n'a pas pu joindre C (ou que son circuit ou sa cloison
    refuse l'appel), son serveur gRPC rend `unavailable` avec la métadonnée `dependency-retry-after` (les secondes à attendre), et
    A répond le même `503`, avec cette attente en `Retry-After`. B a répondu, il va bien : le circuit de A vers B **ne compte pas**
    cet échec, sinon C arrêté ferait refuser les RPC de B qui n'ont pas besoin de lui. C'est le circuit de B vers C qui protège C.
    Il en va de même de **toute erreur passagère de B** (`retry::kind_of` : sa base absente, un verrou mortel, un délai dépassé),
    avec 5 s d'attente quand l'erreur n'en dit pas : une route de A répond `503`, un consumer de A attend le retour de la base de
    B au lieu d'envoyer l'événement en DLQ. Limite : le circuit ne raccourcit pas ces appels, qui durent le temps que B met à
    renoncer à une connexion.
  - Le **circuit est celui de la dépendance** (l'adresse de base de l'appel sortant, le service appelé) et partagé par toutes les
    étapes de l'instance qui l'appellent ; la **cloison est celle de l'étape**. L'état est **en mémoire de chaque instance** :
    chaque réplica apprend pour lui-même. Chaque changement d'état est écrit dans le journal (`circuit breaker changed state`) et
    `eda_runtime::resilience::snapshot()` liste les circuits. Limite : l'état n'est **pas** exposé dans `/metrics` (les services
    ordinaires n'en ont pas) ; c'est un prochain pas, avec une route de métriques.
- **Limite de parallélisme des étapes lourdes** : options `maxConcurrent` et `concurrencyGroup` des étapes dont le travail
  coûte de la mémoire ou du processeur : `hashPassword` et `verifyPassword` (argon2id : **19 Mio par hachage**, exprès),
  `passwordStrength` (l'estimateur), `pdfDocument` (le document entier est en mémoire), `objectPut` et `objectGet` (l'objet
  entier, en base64). Sans limite, cent connexions à la même seconde font 1,9 Gio et l'instance est tuée ; avec
  `maxConcurrent: 4`, quatre hachages tournent et les autres attendent.
  - `maxConcurrent` (1 à 10 000, `E_MAX_CONCURRENT`) : au plus autant d'exécutions en même temps **dans une instance**. Les
    suivantes **attendent leur tour**, dans l'ordre d'arrivée : c'est l'inverse de la cloison d'un appel, parce que le travail
    est local et finit toujours (une requête en attente ne retient qu'elle-même : un flux qui n'a fait que lire rend sa
    connexion avant d'attendre, voir « Persistance et outbox »). La file est **bornée** : au plus `LIMIT_MAX_WAITING` en attente
    par groupe (32 par place par défaut, soit 128 pour 4 places ; `0` : pas de file), la suivante est refusée **tout de suite**
    en `503` avec `Retry-After: 1`. Une attente de plus de `LIMIT_WAIT_MS` (10 000 par défaut) l'est aussi : l'instance est
    saturée, mieux vaut ailleurs. Hors route, ce `503` est un échec du consumer (reprise, puis DLQ).
  - `concurrencyGroup` (minuscules, chiffres, `_`, `-` ; `E_CONCURRENCY_GROUP`) : les étapes du service qui nomment le même
    groupe **partagent ses places**, et doivent demander le même nombre (`E_CONCURRENCY_GROUP_SIZE`). C'est ce qui borne
    vraiment la mémoire : `hashPassword` (inscription, changement de mot de passe) et `verifyPassword` (connexion) dans le
    groupe `argon2` à 4 places ne font jamais plus de 4 hachages à eux tous, soit 76 Mio. Sans groupe, l'étape a ses places
    à elle. Un groupe sans `maxConcurrent` est refusé.
  - Dans la pile générée, l'image règle l'allocateur de la glibc (`MALLOC_ARENA_MAX=2`, seuils `mmap` et `trim` à 128 Kio) :
    la mémoire d'un hachage est rendue au système au lieu de rester dans l'arène de son thread, sans quoi quelques
    connexions à la suite dépassent le plafond du conteneur. Ce plafond est celui de tous les services
    (`pods.serviceMemory`, 160m), ou celui du service : `"memory": "320m"` sur le service (`E_PODS_MEMORY`).
  - Pour `pdfDocument`, la place est tenue **tant que le document vit** (jusqu'à la fin du flux où il est commencé), pas
    seulement pendant `pdfRender`. Pour les autres, le temps de l'étape. Une requête abandonnée rend sa place, ou quitte la file.
  - L'état est en mémoire de chaque instance (`eda_runtime::limit`, livré avec ses tests) : la borne vaut par réplica. La
    limite du pod se calcule donc ainsi : places × coût d'une exécution, plus le reste du service.
- **Document AsyncAPI des topics** : `asyncapi.yaml` à la racine de l'export (et dans l'onglet « Code généré »), le pendant événementiel
  du document OpenAPI de chaque service, **dérivé du même modèle** que les handlers et l'outbox. AsyncAPI 3.0, un document pour le
  projet (les topics sont partagés). Un **canal** est un topic : son nom Kafka, ses partitions et réplicas, le champ qui est la
  clé d'enregistrement (`bindings.kafka.key`), et le topic `<nom>.dlq` où l'outbox déplace un événement après `maxAttempts` échecs
  de publication ; le **message** est l'événement, en protobuf (`application/x-protobuf`), décrit par le schéma de ses champs
  (les mêmes schémas que les documents OpenAPI). Une **opération** `send` est un service qui possède l'événement ou dont un flux le
  publie ; une opération `receive` est un consumer, avec son groupe Kafka (`bindings.kafka.groupId`) et, s'il saute les événements
  déjà traités (`idempotentOn`), le champ qui les identifie. Les identifiants d'opération sont `<Service>_<action>_<topic>` en
  lettres, chiffres et `_`. Absent d'un projet sans topic. Le YAML est écrit par un petit émetteur (chaque texte entre guillemets,
  chaque clé ambiguë aussi : `y`, `no`, `true`…) ; la CI le valide avec le parseur officiel (`@asyncapi/parser`). Limite : le
  document décrit les champs, pas l'encodage protobuf (numéros de champs) : le `.proto` de `contracts/` fait foi.
- **Identifiants** : trois outils, aucun ne change une table à votre place.
  - `newUuidV7()` (opération d'expression, sans argument, un `uuid`) : un UUID **version 7**, dont les 48 premiers bits sont le temps en
    millisecondes : les identifiants se **trient dans l'ordre où ils ont été faits**. Une clé primaire en v7 remplit l'index de sa
    table par la fin et non au hasard (les insertions restent rapides sur une grande table) et un tri par identifiant est un tri
    par date. `newUuid()` (v4, au hasard) reste.
  - `shortId(nombre)` et `fromShortId(texte)` : un entier (`int64`, 0 ou plus) en **texte court** (`UkLWZg`, six caractères ou plus,
    lettres et chiffres) pour une adresse qu'on lit ou qu'on colle (`/factures/UkLWZg`), avec [Sqids](https://sqids.org) (MIT) ; le
    même nombre donne toujours le même texte. `fromShortId` rend `optionnel` : seul **le texte exact** que fait `shortId` est lu (Sqids
    lit beaucoup de textes comme des nombres : deux adresses ne doivent pas nommer la même chose). **Ce n'est pas un secret** :
    Sqids cache l'ordre à l'œil, pas à qui veut le retrouver ; le droit de lire ce qu'un identifiant nomme se vérifie comme pour
    n'importe quel autre, et ce qui ne doit pas se deviner (un jeton) n'est pas un nombre. Seul le service qui les emploie compile
    Sqids (feature `short-id`).
  - `nextNumber { sequence, scope?, start, bind }` : le numéro suivant d'une suite **sans trou**, pour ce que la loi veut numéroté
    un par un (factures, avoirs). Une séquence de base de données (`SERIAL`) ne le fait jamais : elle ne rend pas le numéro d'une
    transaction qui échoue, donc un flux raté laisse un trou. Ici la suite est une ligne de `number_sequences` (créée avec le
    schéma, nom réservé : `E_TABLE_RESERVED`), prise et augmentée d'un en une instruction **dans la transaction du handler** : la
    ligne est verrouillée jusqu'à sa fin, donc deux flux n'ont jamais le même numéro, et un flux qui échoue **rend** son numéro
    (le suivant le reçoit). `scope` (un texte : la société, l'année) fait une suite par valeur, chacune à partir de `start` (1 par
    défaut, 0 ou plus : `E_SEQUENCE_START`) ; `sequence` : minuscules, chiffres, `_.-` (`E_SEQUENCE_NAME`). `bind` reçoit un `int64`.
    **Le prix** : les flux qui numérotent la même suite et le même `scope` s'attendent l'un l'autre ; il faut donc numéroter **le
    plus tard possible**, juste avant ce qu'on écrit avec, et garder court ce qui suit. Limites : pas de numéro formaté (le préfixe, l'année,
    le remplissage de zéros se font avec une expression), pas de choix du type d'identifiant dans l'éditeur de table.
- **Fuseaux horaires et calendrier** : huit opérations d'expression, avec [Jiff](https://github.com/BurntSushi/jiff) (MIT ou
  Unlicense) et la **base IANA embarquée** (le service ne dépend pas du `tzdata` de la machine où il tourne). Un **instant** est un
  entier de **secondes depuis 1970** (`int64`), un **fuseau** son nom IANA (`Europe/Paris`, `America/New_York`, `UTC`).
  `nowSeconds()` ; `localDate(s, fuseau)` : le jour (`2026-03-29`, texte) ; `localTime(s, fuseau)` : la date et l'heure locales avec le
  décalage d'alors (`2026-03-29T03:30:00+02:00`) ; `formatDateTime(s, fuseau, langue)` : la date et l'heure telles qu'une personne les
  lit, à la minute, pour un e-mail ou un événement (`"fr"` : `24/12/2026 à 14:26` ; `"en"` : `12/24/2026, 2:26 PM` ; `"en-GB"` :
  `24/12/2026, 14:26` ; `"de"` : `24.12.2026, 14:26` ; une langue inconnue : `2026-12-24 14:26`, qu'on ne peut pas prendre pour un
  autre jour) ; `startOfDay(s, fuseau)` : l'instant où le jour a commencé ; `addDays(s, n, fuseau)` et
  `addMonths(s, n, fuseau)` ; `parseLocal(texte, fuseau)` : l'instant d'une date et heure écrites **sans décalage**
  (`2026-03-29T10:00` ou `2026-03-29 10:00` ; une date seule est son minuit), **optionnel** (absent si le texte n'en est pas un).
  Ce qui est calendaire suit le calendrier : **un jour n'a pas 86 400 secondes** (82 800 le jour où les horloges avancent, 90 000
  quand elles reculent, et `startOfDay` n'est pas un multiple de 86 400) ; `addDays` et `addMonths` gardent **l'heure sur
  l'horloge** (9 h plus un jour, c'est 9 h le lendemain, 23 ou 25 heures plus tard au changement d'heure), et le 31 plus un mois est
  le dernier jour du mois suivant (31 janvier → 28 février) ; une heure locale qui **n'existe pas** (celle sautée au passage à
  l'heure d'été) est avancée de l'écart, une qui **a lieu deux fois** est la première. Un texte qui porte **son propre décalage ou
  fuseau** (`…+02:00`, `…Z`, `[Europe/Paris]`) n'est pas une heure d'horloge : `parseLocal` le refuse (l'analyseur accepterait
  `+02:00` en l'oubliant, et l'instant serait faux). Un fuseau **écrit dans le flux** est vérifié à l'édition (`E_EXPR_TYPE` : « n'est
  pas un fuseau de la base IANA ») ; un fuseau qui vient des données est vérifié à l'appel : un `400` qui le nomme (aussi pour un
  instant hors des années comptées). Seul le service qui les emploie compile Jiff (feature `time-zones`). **Limites** : pas de type
  « date » ni « heure locale » dans le modèle (un `timestamp` de message reste un `Timestamp` protobuf que les expressions ne lisent
  pas : on passe par des secondes ou du texte), et le fuseau d'un locataire est une valeur qu'on lit et qu'on passe, pas un réglage
  du locataire. Ne nommez pas une variable `now` : dans la syntaxe compacte de l'éditeur, `now` est l'horloge de la base (`Expr::Now`),
  et la variable serait relue comme elle.
- **Journal d'audit** : deux étapes, dans la base du service (table `audit_events`, créée avec le schéma, nom réservé :
  `E_TABLE_RESERVED`), **dans la transaction du handler** : le changement et sa trace sont validés ensemble ou pas du tout, donc le
  journal ne raconte jamais ce qui n'a pas eu lieu et ne manque jamais ce qui a eu lieu.
  - `audit { action, targetType, target, actor, tenant?, before, after }` : **qui** (`actor`, un texte : le compte, la clé, la
    tâche) a fait **quoi** (`action` : `invoice.sent`, minuscules, chiffres, `_.-`, `E_AUDIT_ACTION`) à **quoi** (`targetType`,
    `E_AUDIT_TARGET_TYPE`, et `target`, l'identifiant), pour **quelle société** (`tenant`, vide quand l'entrée n'est celle d'aucune),
    **quand** (l'horloge de la base), avec les **valeurs avant et après**, nommées (`status = "draft"`), une fois chacune
    (`E_PLAIN_FIELD`) et **simples** : texte, nombre, oui/non, uuid ; ni message, ni liste, ni octets, ni `timestamp`
    (`E_PLAIN_VALUE`). Les noms dont la valeur diffère entre l'avant et l'après sont gardés à part (`changed`) pour qu'un écran
    montre ce qui a bougé sans comparer. Les valeurs ne dépassent pas 64 Kio de JSON (413 au-delà).
  - **En ajout seul** : un déclencheur refuse la modification et la suppression d'une entrée (`audit_events is append-only`). Il
    protège le journal de l'application, flux compris, **pas du propriétaire de la base**, qui peut désactiver un déclencheur : si
    la preuve doit tenir contre lui, l'envoi du journal vers un stockage qu'il ne contrôle pas reste à faire.
  - `auditRead { tenant, targetType?, target?, action?, cursor?, limit, bind, nextCursorBind? }` lit le journal d'**une société**
    (`tenant` est obligatoire : une société lit les siennes et pas celles d'une autre), **le plus récent d'abord**, par pages
    de 1 à 200 (50 par défaut, `E_AUDIT_PAGE`) avec un **curseur** (l'`id` de la dernière entrée lue) et non un décalage : une page ne
    glisse pas quand des entrées s'écrivent entre-temps. `bind` reçoit une liste du schéma API **`AuditEntry`** (`id` int64, `at`,
    `actor`, `action`, `target_type`, `target_id`, `before`, `after` : textes, `before` et `after` étant du JSON, vide s'il n'y en a
    pas, et `changed` : liste de textes ; `E_AUDIT_SCHEMA`, nom non renommable) ; `nextCursorBind` reçoit le curseur de la page
    suivante (un `int64` optionnel, absent à la dernière), à redonner en `cursor`.
  - Limites : pas de route de lecture générée (le flux qui lit pose ses droits : qui voit le journal), pas de rétention ni de purge,
    pas de signature des entrées, pas de diff champ par champ au-delà de la liste `changed`.
- **Drapeaux de fonctionnalité** : l'étape `flag { key, subject, properties, enabled, rollout, bind, variantBind? }` répond (un booléen
  dans `bind`, la variante dans `variantBind`) à « ce drapeau est-il allumé pour ce sujet ? » : livrer du code éteint, l'allumer pour
  quelques-uns puis pour tous, le rééteindre, **sans déployer**. Le drapeau est une ligne de `feature_flags` (créée avec le
  schéma, nom réservé : `E_TABLE_RESERVED`) qu'un opérateur change **en une instruction SQL** : `UPDATE feature_flags SET
  rollout_percent = 25 WHERE key = 'new_checkout'`, ou `SET enabled = false` pour l'éteindre. L'étape dit seulement **d'où le drapeau
  part** quand la table n'a pas encore de ligne pour la clé (`enabled`, éteint par défaut ; `rollout`, 0 à 100, `E_FLAG_ROLLOUT`) : la
  ligne est alors écrite, et **jamais écrasée par un déploiement**. Un drapeau est **allumé** pour un sujet quand : il est activé ;
  **toutes** ses `rules` (liste JSON de `{"property": "plan", "in": ["pro", "team"]}`, `{"property": "country", "equals": "FR"}` ou
  `{"property": "plan", "not_in": ["free"]}`) s'appliquent aux `properties` de l'étape (valeurs simples nommées ; une propriété non
  donnée ne satisfait aucune règle, une règle illisible n'allume rien) ; et le sujet tombe dans la part du déploiement : la clé et le
  sujet sont hachés (SHA-256) en un nombre de 0 à 99, allumé s'il est sous `rollout_percent`. **Un même sujet a toujours la même
  réponse**, **augmenter le pourcentage n'ajoute que des sujets et n'en retire jamais** (personne ne clignote pendant qu'un
  déploiement s'élargit), et deux drapeaux ne choisissent pas les mêmes sujets (la clé est dans le hachage). Avec `variants` (liste JSON
  de `{"name": "blue", "weight": 50}`), les sujets allumés reçoivent une variante, par un second hachage, en proportion des poids,
  aussi de façon stable. La ligne est lue dans la transaction du handler, par sa clé primaire. Nom du drapeau : minuscules,
  chiffres, `_.-` (`E_FLAG_NAME`). Limites : pas de cache (une lecture indexée par question), pas d'interface pour éditer les drapeaux
  (SQL), pas de ciblage en pourcentage par propriété, pas d'historique des changements (l'étape `audit` peut le tenir).
- **Règles de champ** : un champ d'un schéma API reçu par une route, ou d'un schéma proto reçu par un RPC, peut porter des règles
  (`rules`), vérifiées par le handler généré **avant toute étape**, dans l'ordre des champs. Une route répond 400, un RPC
  `invalid argument` (voir « Réponse » plus bas).
  - `length` (`min`, `max`) : entre `min` et `max` **caractères** (pas octets), texte rogné avant d'être compté ; la borne
    haute est ce qui empêche un mot de passe gigantesque d'arriver jusqu'à argon2 (`E_RULE_LENGTH` si elle est
    impossible à satisfaire) ;
  - `email` : `local@domaine.tld`, 254 caractères au plus, avec les caractères d'une adresse sans guillemets et aucune partie
    vide entre deux points : ce que le service mail sait envoyer (un test du service mail le vérifie). Les espaces autour sont
    **retirés de la valeur transmise aux étapes**. Un contrôle de forme : seul un message envoyé à l'adresse dit si elle existe ;
  - `siren` : 9 chiffres et clé de Luhn valide ;
  - `siret` : 14 chiffres et clé de Luhn valide ; pour La Poste (SIREN 356000000), une somme des chiffres multiple de 5
    convient aussi ;
  - `vatNumber` : code pays de deux lettres puis 2 à 13 lettres ou chiffres, sans distinction de casse. Un contrôle de forme :
    ni la liste des pays, ni la clé propre à chacun, ni l'existence du numéro (VIES) ;
  - `date` (`min`, `max` facultatifs, compris) : un jour qui existe, écrit `AAAA-MM-JJ` (`E_RULE_DATE`). Laissé vide, un champ
    optionnel arrive **absent** aux étapes : une chaîne vide n'est pas une date pour PostgreSQL ;
  - `oneOf` : une valeur d'une liste fermée, à la lettre : `values`, ou `list` : `currencies` (codes actifs d'ISO 4217, sans les
    métaux ni les unités de compte) ou `timeZones` (noms de la base IANA) (`E_RULE_ONE_OF`) ;
  - `range`, sur un nombre (`int32`, `int64`, `float`, `double`) : `min`, `max`, `exclusiveMin`, `exclusiveMax`, `maxDecimals`
    (`E_RULE_RANGE`) ;
  - `pattern` : une expression régulière que **le texte entier** doit suivre (ni `^` ni `$` à écrire), 500 caractères au plus. Le
    moteur ne revient jamais en arrière : le temps croît avec la longueur du texte et rien d'autre, sans assertion avant ou
    arrière ni référence (`E_RULE_PATTERN`) ;
  - `gtin` : EAN-8, UPC-A, EAN-13 ou GTIN-14 avec sa clé, espaces retirés.

  `normalize` (`trim`, et `upper` ou `lower`) change le texte **avant** ses règles, et les étapes le reçoivent ainsi : une limite de
  débit ou un index unique ne voit plus qu'une forme d'un code ou d'une adresse (`E_NORMALIZE`).

  **Réponse.** Un projet qui fixe `validation.language` (`fr`, `en`), ou qui emploie `normalize`, `ruleMessages`, une règle plus
  récente que `vatNumber` ou une règle sur un RPC, nomme **tous** les champs refusés (100 au plus), en anglais sans langue fixée :

  ```json
  { "error": "lines[0].quantity: 1 au minimum", "message": "lines[0].quantity: 1 au minimum", "code": "CHAMP_INVALIDE",
    "fields": [{ "path": "lines[0].quantity", "rule": "range", "params": { "min": 1 }, "message": "1 au minimum" }] }
  ```

  `error` est le premier, toujours écrit `chemin: message`. Un champ absent a la règle `required` ; tous les absents sont dits
  d'abord, les règles ne sont vérifiées qu'ensuite. `ruleMessages` remplace le texte d'une règle du champ (`{"range": "…"}`, ou
  `required`) ; il est écrit tel quel, quelle que soit la langue (`E_RULE_MESSAGE`). Un RPC envoie les mêmes champs dans les
  détails de son `invalid argument` (les premiers, dans 4 Ko) ; le service qui l'appelle par `callRpc` les transmet : 400 pour une
  route, avec les chemins du schéma **du RPC**. Tous les autres projets gardent leurs réponses : le premier champ refusé, un
  texte en anglais, sans `code` ni `fields`.

  **Langue du reste du runtime** (`runtime/src/language.rs`, écrit à l'export). `validation.language` traduit aussi `rateLimit`, un
  code TOTP ou de secours refusé, une clé d'accès refusée, `verifyPassword`, un mot de passe trop long pour `hashPassword`,
  `verifyChallenge`, et le texte générique des 5xx (dont le 503 d'une étape `maxConcurrent` saturée : son détail reste dans les
  journaux). Un client reconnaît ces refus à leur statut, pas à leur texte. Ne sont pas traduits : les refus qui s'adressent à un
  programme (jeton, signature, clé d'API, quota), GraphQL, un JSON illisible ou d'un mauvais type (422), un paramètre de
  chemin invalide, un fichier CSV refusé.

  `validation.warnUnboundedText` signale les textes reçus par une route sans longueur maximale (`W_TEXT_UNBOUNDED`, un
  avertissement par schéma ; `pattern` ne compte pas comme une borne).

  Pour `siret`, `vatNumber` et `gtin`, **tous les espaces** (insécables compris) sont retirés de la valeur transmise aux étapes.
  Avec elles, `oneOf` et `pattern`, un champ optionnel peut être vide (un formulaire envoie ainsi un champ laissé blanc) ;
  obligatoire et vide, il est refusé.
  Un champ **`uuid`** d'un schéma API est contrôlé sans qu'aucune règle le demande, où que la route le lise (chaîne de requête,
  corps, en-tête, liste, schéma imbriqué) : un texte que PostgreSQL ne lirait pas est un 400 qui nomme le champ (`uuid` dans
  `fields`), au lieu d'un 500 au cast. Optionnel et vide, il est absent pour les étapes ; vide, un champ `lenient` passe tel
  quel. Un paramètre de chemin a son propre contrôle, et un RPC n'en a pas.
  Un champ optionnel n'est vérifié que s'il est présent, une liste élément par élément, un schéma imbriqué par ses propres
  règles, avec le chemin dans le message (`company.name : …`). Chaque sorte de règle une fois par champ (`E_RULE_DUPLICATE`) ;
  seulement sur des champs texte, ou des nombres pour `range` (`E_RULE_TYPE`), de schémas API ou proto (`E_RULE_KIND`) ; et un
  schéma dont les règles ne sont jamais vérifiées, parce qu'aucune route ni aucun RPC ne le reçoit, directement ou imbriqué,
  donne `W_RULE_UNUSED`.
- **Webhooks signés** : l'étape `verifyHmac` authentifie une route par la signature de son **corps brut**, sans session
  (`POST /webhook/stripe`). La signature est le HMAC-SHA256 de `horodatage.corps`, envoyée dans l'en-tête choisi sous la
  forme `t=<secondes unix>,v1=<hex>` (le schéma de Stripe ; plusieurs `v1=` sont acceptés, pendant la rotation d'un
  secret). Le secret est lu dans la variable d'environnement indiquée, et **le service ne démarre pas sans elle**.
  L'horodatage doit être à moins de `toleranceSecs` (300 par défaut) de l'horloge du service, ce qui arrête le rejeu. Toute
  signature absente, illisible, périmée ou fausse répond `401 invalid signature` sans dire laquelle (la raison va dans les
  journaux) ; la comparaison est en temps constant. Un corps correctement signé mais qui n'est pas le JSON attendu répond 400.
  Le handler généré lit les octets, vérifie, puis seulement désérialise : l'étape est donc **la première de la route**, une
  seule fois, et la route a un corps (POST, PUT, PATCH) ; sinon `E_HMAC_POSITION`, `E_HMAC_DUPLICATE`, `E_HMAC_METHOD`.
  Aussi `E_HMAC_HEADER`, `E_HMAC_SECRET_ENV`, `E_HMAC_TOLERANCE` et `E_HMAC_OUTSIDE_ROUTE`. Seul ce schéma est géré ; un
  autre (GitHub, Shopify) demanderait un autre format d'en-tête.
  **Archiver le corps reçu, octet pour octet** : un champ texte du schéma de requête de source `{"from":"rawBody"}` reçoit les
  octets exacts du corps en base64 (alphabet standard), lus avant tout parsing (après la vérification de signature s'il y en
  a une). Il se passe à `objectPut` (`body: input.raw`, vers Garage, MinIO ou AWS) ou s'écrit dans une colonne texte. Un seul
  champ par schéma, route POST/PUT/PATCH à corps JSON (`E_SOURCE_RAW_ROUTE`, `E_SOURCE_RAW_DUPLICATE`) ; le champ n'est pas
  dans le contrat OpenAPI. La limite de corps d'axum (2 Mio) s'applique.
- **CORS** : les origines autorisées se règlent avec `CORS_ORIGINS` (`*` par défaut, à restreindre en production). `Retry-After`
  est exposé (`Access-Control-Expose-Headers`) : une page d'une autre origine lit combien de temps attendre après un 429 ou un 503.
- **Ports** : chaque service a un port HTTP (`<SERVICE>_HTTP_PORT`), distinct des autres ports du projet. gRPC et HTTP
  tournent dans le même processus.
- **Validation** : chemin bien formé (`E_ROUTE_PATH`), pas deux routes de même méthode et même forme
  (`E_DUPLICATE_ROUTE`), paramètres présents dans la requête (`E_ROUTE_PARAM`), query string limitée aux champs
  simples (`E_ROUTE_QUERY_FIELD`), schémas de type `api` (`E_ROUTE_SCHEMA_KIND`).

**Le configurateur d'endpoint.** Cliquer une route (sur un service du canvas, dans l'arbre à gauche, ou en créer une)
remplace le canvas par un écran en deux colonnes : à gauche la **logique** (les étapes de la route), à droite le
**contrat JSON** : la requête (chaque champ dit d'où il vient : chemin, query ou corps) et la réponse, chacune avec
l'édition de son schéma et un exemple de JSON. La **réponse est produite par la logique** : sous le JSON, chaque champ lit
une valeur calculée par les étapes (l'étape « Répondre »). Pour une réponse qui demande plusieurs requêtes (plusieurs
tables, des listes), « Construire la réponse par la logique » ajoute une variable du type du schéma de réponse,
remplie en Rust avec `tx`, dont chaque champ alimente la réponse ; le bloc SQL le fait sans écrire de Rust. Une variable peut en effet porter un schéma entier,
construit en Rust (`E_LET_VALUE` si on essaie autre chose). « ← Architecture » ramène au canvas.

Une réponse imbriquée ou agrégée (sous-objets, sous-listes, compteurs, `GROUP BY`, page) se compose avec le bloc SQL et l'étape « Répondre », sans Rust : voir [Tables et bloc SQL](#tables-et-bloc-sql). Pas encore : `HAVING` et jointure d'une table à elle-même (une requête plus riche s'écrit en Rust avec `tx`) ; les appels d'une API externe ont leur propre étape (*Appeler une API HTTP*).

### Tables et bloc SQL

Chaque service a sa base ; la vue **Tables** (onglet de la barre du haut) sert à concevoir ses tables : colonnes,
type (`string`, `bool`, `int32`, `int64`, `float`, `double`, `timestamp`, `uuid`, `jsonb`), nullable, clé primaire,
valeur par défaut SQL. Le SQL de la table est affiché à côté. Au démarrage, le service applique le schéma de façon
**additive** : `CREATE TABLE IF NOT EXISTS` puis `ADD COLUMN IF NOT EXISTS` pour chaque colonne, donc une colonne
ajoutée dans la conception arrive dans une base existante (elle est nulle par défaut, pour ne pas échouer sur des lignes
déjà là). Renommer, supprimer ou convertir passe par l'historique décrit plus bas.

Une table porte aussi trois listes de contraintes, appliquées **après** toutes les tables et toutes les colonnes (une
clé étrangère peut donc viser une table définie plus loin) :

- **`UNIQUE`** (`uniques`) : une contrainte nommée sur une ou plusieurs colonnes ;
- **index** (`indexes`) : un index nommé sur une ou plusieurs colonnes, éventuellement `unique` ; l'ordre des colonnes
  est celui de l'index ;
- **clés étrangères** (`foreignKeys`) : `columns[i]` référence `refColumns[i]` de `refTable`, dans la base du même
  service. Elles peuvent être **composites**, avec `onDelete` / `onUpdate` (`noAction`, `restrict`, `cascade`,
  `setNull`, `setDefault`).

#### Renommer, supprimer, convertir : l'historique des changements

Le projet est un instantané du schéma, pas une suite de migrations : un renommage ne se déduit pas de deux instantanés
(`a` disparaît, `b` apparaît : renommage, ou suppression et ajout ?). Il est donc **enregistré** dans le projet, par
des champs optionnels (absents d'un projet ancien, qui se rouvre et génère les mêmes migrations qu'avant) :

- **`renamedFrom`** (colonne ou table) : les anciens noms, du plus ancien au plus récent ; `[a, b]` sur `c` rejoue
  `a → b` puis `b → c`. Chaque pas ne s'exécute que si l'ancien nom existe dans la base et pas le nouveau
  (`information_schema`), donc une base à n'importe quel état intermédiaire, ou déjà à jour, arrive à l'état actuel sans
  perdre ses lignes ni échouer à la deuxième exécution. Les renommages passent **avant** les `CREATE TABLE` / `ADD COLUMN`,
  sinon la colonne serait recréée vide à côté de l'ancienne ; ceux des tables avant ceux des colonnes. Contraintes, index
  et clés étrangères suivent la colonne (Postgres les rattache à la colonne, pas à son nom).
- **`droppedIndexes`** (table) : les noms des index et contraintes d'unicité retirés de la conception. Sans cela un index
  unique resterait dans une base existante et continuerait de refuser ce que la conception permet. La migration fait
  `ALTER TABLE … DROP CONSTRAINT IF EXISTS` puis `DROP INDEX IF EXISTS`. Un nom encore présent dans la table est refusé
  (`E_DROPPED_NAME`). Un index qui **garde son nom** mais change de colonnes ou d'unicité n'a pas besoin d'y figurer : avant
  son `CREATE INDEX IF NOT EXISTS`, la migration supprime celui de la base s'il diffère (rien ne se passe sur une base à jour).
  L'éditeur remplit la liste quand on supprime un index ou une contrainte d'unicité.
- **`droppedColumns`** (table) et **`droppedTables`** (service) : la suppression est une liste explicite, jamais
  déduite de l'absence : `DROP COLUMN IF EXISTS … CASCADE` / `DROP TABLE IF EXISTS … CASCADE`. `CASCADE` retire aussi
  les index, contraintes et clés étrangères bâtis sur l'élément. Les suppressions viennent **avant** les contraintes de
  la conception (un index de même nom redéfini sur d'autres colonnes est recréé, pas ignoré).
- **`retypedFrom`** (colonne) : l'ancien type. La colonne est convertie (`ALTER COLUMN … TYPE … USING col::type`, valeur
  par défaut ôtée puis remise) quand le type en base n'est pas encore le type actuel. Les conversions admises sont celles
  qui gardent le sens : nombres entre eux, `bool` et `int32`, tout vers `string`, `string` vers tout
  (`E_RETYPE_UNSUPPORTED` sinon : supprimer et recréer la colonne) ; `W_RETYPE_LOSSY` prévient quand une valeur peut ne pas
  convenir (le démarrage s'arrête alors, dans la transaction, sans rien modifier). Une colonne d'une clé étrangère ne
  change pas de type seule (`E_RETYPE_FK`).
- **`nullableFrom`** (colonne) : le caractère nul d'avant. Devenir obligatoire remplit d'abord les nulls avec la valeur par
  défaut puis `SET NOT NULL` (`W_REQUIRED_NO_DEFAULT` sans défaut : le démarrage s'arrête si une ligne est nulle) ; devenir
  facultative est `DROP NOT NULL`.

Validation : un ancien nom n'est le nom actuel d'aucune table ou colonne, n'est l'ancien nom que d'un seul élément et n'est
pas aussi supprimé (`E_RENAMED_FROM`) ; un nom supprimé n'est plus une colonne ou une table du projet (`E_DROPPED_NAME`).
Le schéma applique tout dans **une transaction** avec un verrou consultatif : un échec ne laisse rien de moitié fait.

Dans la vue Tables : renommer une table ou une colonne **à même le champ** l'enregistre (`sb_app::rename::table` et
`::column`, qui suivent aussi contraintes, clé étrangère, colonne du tenant et étapes SQL de la table) ; revenir à un
ancien nom coupe l'historique au lieu de le boucler. Supprimer une colonne ou une table demande une **confirmation** qui
dit ce qui est perdu (valeurs, lignes, contraintes, clés étrangères, étapes SQL à corriger) ; le changement de type et de
caractère nul s'enregistre en éditant la colonne, et une conversion sans cast sensé est refusée. Un bloc « Historique des
changements » liste ce qui est rejoué et permet de l'oublier une fois toutes les bases à jour. La vitrine en montre : `orders.amount`
s'appelait `total`, `legacy_flag` et la table `order_drafts` sont supprimées.

Preuve : `scripts/verify-migrations.sh` génère un projet ancien et le projet nouveau avec le vrai générateur, applique
l'ancien schéma à un PostgreSQL 16 jetable avec des données, puis le nouveau deux fois : les valeurs survivent au
renommage (colonne et table), à la conversion `text → integer` et au passage en obligatoire, la colonne et la table
supprimées disparaissent, l'index suit la colonne et la seconde exécution ne change rien (colonnes, index, contraintes).
Non vérifié : un renommage à contrainte `UNIQUE`/clé étrangère composite sur une vraie base, les conversions
`timestamp ↔ string` (le texte rendu par PostgreSQL n'est pas du RFC 3339), un service démarré de bout en bout sur une
base migrée.

Postgres n'a pas de `ADD CONSTRAINT IF NOT EXISTS` : les contraintes `UNIQUE` et les clés étrangères sont ajoutées dans
un bloc `DO $$ … $$` qui teste d'abord `pg_constraint`, les index avec `CREATE [UNIQUE] INDEX IF NOT EXISTS`. Le
démarrage reste donc rejouable. Retirer une contrainte du projet ne la supprime
pas d'une base existante (seule la suppression de sa colonne ou de sa table l'emporte), et une contrainte déjà créée n'est pas modifiée si on change ses colonnes sans changer son nom.

Règles vérifiées (`validate.rs`) : un nom de contrainte ou d'index est en snake_case, 63 caractères au plus, et partage
l'espace de noms du service avec les tables (`E_DUPLICATE_CONSTRAINT`, `E_CONSTRAINT_NAME`) ; les colonnes existent, sans
doublon (`E_CONSTRAINT_UNKNOWN_COLUMN`, `E_CONSTRAINT_DUPLICATE_COLUMN`, `E_CONSTRAINT_NO_COLUMNS`) ; une clé étrangère
vise une table du service (`E_FK_UNKNOWN_TABLE`), associe autant de colonnes que de colonnes visées (`E_FK_ARITY`), de
même type deux à deux (`E_FK_TYPE`), et ces colonnes visées forment la clé primaire, une contrainte `UNIQUE` ou un
index unique de la table cible, dans n'importe quel ordre (`E_FK_NOT_UNIQUE`) ; `setNull` exige des colonnes nullables
(`E_FK_SET_NULL`) et `setDefault` des colonnes avec défaut (`E_FK_SET_DEFAULT`). Dans la vue Tables, ces diagnostics
s'affichent sous la contrainte concernée, et renommer une table ou une colonne suit les contraintes qui la citent.

Deux réglages de table, pour les données qui appartiennent à un tenant et qu'on ne supprime pas vraiment :

- **`tenantColumn`** : une colonne obligatoire de type texte (`string` ou `uuid`, `E_TENANT_COLUMN`). Tout bloc SQL sur la table
  est **filtré par cette colonne** (`AND tenant_id = $n`) et toute insertion la renseigne, à partir de la variable **du même nom**
  que le flux a liée avant (`let tenant_id` depuis le jeton vérifié) : l'auteur ne peut pas l'oublier, ni lire, modifier ou
  supprimer les lignes d'un autre tenant avec ces blocs. Sans cette variable, ou d'un autre type, c'est `E_TENANT_SCOPE` ; écrire la
  colonne dans les valeurs (ce qui déplacerait la ligne chez un autre) ou la filtrer soi-même est refusé (`E_TENANT_MANUAL`). Elle
  n'est pas exigée dans les valeurs d'une insertion : le générateur la pose. **Une valeur vide est une valeur** : un jeton sans tenant
  donnerait des lignes sans tenant, à refuser avant (la vitrine : un `Fail 403` si `claims.tid` est vide).
- **`softDelete`** : la table a une colonne `deleted_at`, timestamp nullable (`E_SOFT_DELETE_COLUMN` ; l'éditeur l'ajoute en
  cochant la case). Une suppression devient `UPDATE … SET deleted_at = now() WHERE … AND deleted_at IS NULL` (le `RETURNING` rend
  toujours la ligne, une seconde suppression est « introuvable » et ne déplace pas la date) ; lectures, mises à jour et suppressions
  ignorent les lignes datées. Écrire `deleted_at` soi-même est refusé (`E_SOFT_DELETE_MANUAL`). Les contraintes `UNIQUE` et les clés
  primaires continuent de compter les lignes supprimées : un e-mail supprimé ne peut pas être recréé tel quel.

Ces filtres ne s'appliquent qu'aux blocs SQL : un bloc *Code Rust* qui écrit sa propre requête les contourne. Les clés
étrangères composites `(tenant_id, id)` qui empêchent une ligne de viser un autre tenant s'ajoutent à la main (voir plus haut).
Vérifié sur le code généré avec PostgreSQL : un tenant ne lit ni ne supprime la note d'un autre (404), la suppression laisse la
ligne datée, une seconde suppression est un 404 qui ne change pas la date.

Une colonne **`jsonb`** est un document JSON que les flux voient comme du texte, comme `timestamp` : lue avec
`col::text`, écrite avec `$n::jsonb` (un texte qui n'est pas du JSON fait échouer la requête à l'exécution, Postgres le
refuse). Postgres normalise le document (l'ordre des clés n'est pas conservé).

Le bloc **SQL** est un bloc de logique à part entière. Il lit une table du service dans la transaction du handler :

- **Lire** : on coche les colonnes. Le bloc est **prédictif** : la variable (`order`) est typée d'après les colonnes
  cochées, donc `order.status` est proposé dans les étapes suivantes (et refusé si la colonne n'est plus cochée,
  `E_UNKNOWN_PATH`). Une colonne nullable donne un champ optionnel ; `timestamp` et `jsonb` se lisent en
  texte (ISO 8601 pour les dates), `uuid` comme un `uuid`. Une seule ligne (`404` si aucune ne correspond) ou **plusieurs** (liste, à convertir vers
  un schéma avec « Vers un schéma » : les colonnes de même nom remplissent ses champs, `E_SQL_INTO_FIELD` sinon ; pour des
  sous-objets, des sous-listes et des agrégats, voir « Réponses imbriquées et agrégées » plus bas),
  avec tri et limite. À la création du bloc, la condition est déjà posée : la clé primaire est rapprochée de la
  valeur de même nom dans la requête (`order_id = input.order_id`).
- **Insérer / Modifier / Supprimer** : les valeurs sont typées par leur colonne, une colonne obligatoire sans défaut
  doit recevoir une valeur (`E_SQL_MISSING_VALUE`), et une modification ou une suppression **sans condition** est
  refusée (`E_SQL_NO_WHERE`).

- **Renvoyer la ligne** (`RETURNING`) : un *Insérer*, *Modifier* ou *Supprimer* peut donner en retour les colonnes cochées
  de la ligne écrite, dans la **même instruction**, et la lier à une variable typée comme celle d'une lecture (liste,
  « vers un schéma » : mêmes règles). C'est ce qui rend atomique la consommation d'un jeton à usage unique (vérification
  d'e-mail, réinitialisation de mot de passe, invitation) : `UPDATE auth_tokens SET used = true WHERE token_hash = … AND
  used = false AND expires_at > now() RETURNING account_id`. Un `SELECT` puis un `UPDATE` laisseraient une fenêtre où deux
  requêtes simultanées passent toutes les deux ; avec une seule instruction, la seconde attend le verrou de la ligne,
  relit `used = true` et ne renvoie rien (vérifié sur PostgreSQL avec deux sessions concurrentes).
- **Maintenant** (`now()`) : une valeur ou une condition d'un bloc SQL peut être l'horloge de la base, pour une colonne
  `timestamp` seulement (`E_NOW_COLUMN`) ; ailleurs, c'est `E_NOW_OUTSIDE_SQL`. Elle n'ajoute aucun paramètre : `now()`
  est écrit dans la requête. Utiliser l'horloge de la base plutôt que celle du service évite les décalages entre instances.
- **Si aucune ligne** : quand un bloc attend **une** ligne (une lecture, ou un `RETURNING`) et n'en trouve pas, la route
  répond 404 par défaut. Une route peut choisir autre chose (`missing` : un statut d'erreur et un message fixe), par exemple
  un 400 « jeton invalide ou expiré » identique pour un jeton inconnu, expiré ou déjà utilisé, ou un 401 identique pour un
  compte inconnu. Routes seulement, et seulement pour une ligne : `E_SQL_MISSING_OUTSIDE_ROUTE`, `E_SQL_MISSING_USELESS`,
  `E_SQL_MISSING_STATUS`, `E_SQL_MISSING_MESSAGE`.
  **Ou continuer sans elle** : `foundBind` sur un `select` d'une ligne nomme une variable (`bool`) qui dit si la ligne
  existait ; sans ligne, le flux continue et `bind` est la ligne vide (textes vides, zéros, champs optionnels absents).
  Pour une connexion à temps constant (vérifier le mot de passe même quand le compte n'existe pas), un objet « du cache ou
  de la base », des préférences qui n'existent pas encore. Dans tous les handlers. Pas avec `missing`, ni pour une liste
  ou une lecture imbriquée (`E_SQL_FOUND_BIND`) ; l'OpenAPI de la route n'annonce alors plus le 404 de la table.
- **Si une contrainte est violée** : une route répond **409**, sans rien de la base dans la réponse (le détail est dans les
  journaux) : `DEJA_UTILISE` pour une valeur unique déjà prise (SQLSTATE 23505), `REFERENCE_EN_CONFLIT` pour une clé étrangère
  (23503, 23001 : la ligne liée n'existe pas, ou celle qu'on supprime est encore utilisée). C'est vrai de toute écriture d'une
  route, étape *Code Rust* comprise. `onConflict` sur un *Insérer*, *Modifier*, *Supprimer* ou *upsert* donne sa propre réponse à
  une contrainte : `"onConflict": [{ "constraint": "products_sku_uq", "status": 409, "code": "SKU_DEJA_UTILISE", "message": "…" }]`
  (`status` vaut 409 s'il est omis ; `params` joint des valeurs, voir *Dire ce qui bloque*). `constraint` est une contrainte unique, un index unique ou une clé étrangère de la table, ou
  `<table>_pkey` pour sa clé primaire ; pour une modification ou une suppression, aussi la clé étrangère d'une autre table qui
  pointe sur elle. Un nom que l'étape ne peut pas violer est refusé (`E_SQL_ON_CONFLICT_CONSTRAINT`) ; de même un doublon, un
  statut ou un message invalide (`E_SQL_ON_CONFLICT_DUPLICATE`, `_STATUS`, `_MESSAGE`) et une étape hors d'une route
  (`E_SQL_ON_CONFLICT_OUTSIDE_ROUTE`). La transaction est annulée : ni ligne, ni événement, ni écriture de cache.
  **Pas de `count` avant l'insertion** : entre les deux, une autre requête peut passer, et c'est l'index qui tranche ; `insert` +
  `onConflict` suffit, avec une requête de moins (`create_note` de l'exemple `showcase`). Sur une table à suppression douce,
  l'index voit aussi les lignes supprimées : leur valeur reste prise. Un consommateur ou un job garde son comportement (nouvel
  essai, puis file d'erreurs) ; un RPC le dit à la route qui l'appelle, qui répond ce 409 (voir *callRpc*) ; pour « insérer ou mettre à jour » sans erreur, c'est l'upsert.
  Une contrainte de contrôle (23514) reste un 500 : le modèle n'en déclare pas, le flux aurait dû refuser la valeur.

**Lectures avancées** (une lecture seulement, `select`) :

- **Jointures** (`joins`) : d'autres tables du service, `inner` (seules les lignes qui ont une correspondance) ou `left` (toutes
  les lignes d'avant, colonnes nulles sans correspondance). Chaque jointure dit ses paires de colonnes (`on`, toutes ensemble) ; dans
  l'éditeur on choisit une **clé étrangère** déclarée (dans un sens ou dans l'autre) qui remplit les paires, ou on les règle à la
  main dans des listes. Une table n'est jointe qu'une fois. Les colonnes d'une table jointe s'écrivent `table.colonne` (dans
  `columns`, `where`, `orderBy`, `thenBy` ; sans préfixe, c'est la table du bloc) et leur champ dans la ligne s'appelle
  `table_colonne` (le préfixe peut être fixé par `alias` sur la jointure ; un renommage de la table le pose pour que les schémas
  « vers un schéma » gardent leurs noms de champs). Les colonnes d'une table jointée à gauche sont **optionnelles**. Le SQL d'un
  bloc sans jointure est inchangé, mot pour mot.
- **Nom de champ par colonne** : `columnAs` (`{"authors.email": "email"}`) donne à une colonne cochée le nom de son champ dans la
  ligne, à la place de `colonne` ou `table_colonne` ; la clé est une des `columns` (`E_SQL_ALIAS_COLUMN`), le nom un identifiant
  snake_case (`E_SQL_ALIAS_NAME`), deux colonnes ne donnent pas le même champ (`E_SQL_COLUMN_CLASH`). Un renommage de la colonne
  suit la clé et laisse le nom du champ (les schémas « vers un schéma » ne bougent pas).
- **Les règles de chaque table tiennent** : le filtre `tenantColumn` et `deleted_at` de chaque table jointe sont posés par le
  générateur dans le `ON` de la jointure (et non dans le `WHERE`, pour qu'une jointure à gauche reste une jointure à gauche : une
  ligne d'un autre tenant, ou supprimée, n'est « pas de correspondance », elle ne fait pas disparaître la ligne de gauche). Le
  tenant d'une table jointe vient de la variable de même nom que la colonne, comme pour la table du bloc (`E_TENANT_SCOPE` si elle
  manque) ; filtrer soi-même sa colonne est refusé (`E_TENANT_MANUAL`).
- **Tests de condition** (`test` sur chaque condition) : `compare` (défaut, avec `op`), `in` (appartient à une liste du flux,
  `= ANY`), `contains` / `startsWith` (insensible à la casse ; les `%` et `_` de la valeur sont du texte, pas des jokers ;
  colonne texte, ou uuid, int32 et int64 comparés tels qu'ils s'écrivent), `isNull` / `isNotNull` (sans valeur).
  `E_SQL_TEST_VALUE`, `W_SQL_NEVER_NULL`.
  `ignoreAccents: true` (`contains` et `startsWith` sur une colonne texte) : « equerre » trouve « Équerre », « oeillet » trouve
  « œillet ». Les deux côtés sont décomposés (`normalize(…, NFD)`) et perdent leurs accents dans la requête, sans extension
  PostgreSQL ; `ø` et `ß` restent ce qu'ils sont. Aucun index ordinaire ne sert une telle recherche.
  `optional: true` : un filtre que la requête peut ne pas donner. Sans valeur (champ absent, texte vide, liste vide ou faite de
  textes vides, comme `split("", ",")`), la condition garde toutes les lignes, ses alternatives comprises
  (`($1 IS NULL OR a OR b)`) ; dans une alternative, une valeur absente ne correspond à rien. Refusé (`E_SQL_OPTIONAL`) sur un
  `update` ou un `delete`, qui toucheraient alors toutes les lignes, sur une alternative, et sans valeur à lire (`isNull`, `now`).
  Une condition peut porter `or` : une liste d'alternatives (elles-mêmes conditions, imbriquables) ; elle devient `(a OR b OR c)` au milieu des `AND` du `where`. Chaque alternative est validée comme une condition à part.
- **Upsert** : `op: upsert` + `conflict` (colonnes de la clé unique) = `INSERT … ON CONFLICT (clé) DO UPDATE SET` : les autres colonnes écrites prennent la nouvelle valeur (`EXCLUDED`), sauf la clé primaire : la ligne existante garde son identifiant, que d'autres lignes peuvent référencer. Une colonne à écrire seulement à l'insertion s'omet des `values` et prend son `default`. Sur une table à tenant, une ligne d'un autre tenant portant la clé n'est jamais écrasée (`WHERE table.tenant = EXCLUDED.tenant`). Refusé sur une table à suppression douce (`E_SQL_UPSERT_SOFT_DELETE`). La clé doit correspondre à un index unique de la table.
- **Tri sur plusieurs colonnes** : `orderBy` + `descending`, puis `thenBy` (colonne, sens). Dans un select (pas dans ses
  `children`), chacun peut aussi nommer le `field` d'un champ calculé ou d'un agrégat par ligne ; un tel tri ne porte pas de
  curseur (`E_SQL_CURSOR_COLUMN`). Une colonne que le select convertit en texte (date, uuid, jsonb), ou dont `columnAs` donne
  le nom à une autre, s'écrit `"table"."colonne"` dans le `ORDER BY` : seule, PostgreSQL y lirait la valeur du select, sans
  index.
- **Tri choisi par la requête** : `orderFrom` : `{key, choices, descending}`. `key` est un texte du flux, `choices` une liste fermée
  (`{"product": "products.name", "quantity": "signed_qty"}` : nom du tri → colonne, champ calculé ou agrégat), `descending` un
  booléen du flux qui vaut pour toutes les clés (absent : celui de l'étape). Clé absente ou vide : `orderBy`, obligatoire ; clé
  inconnue : 400 qui cite les noms acceptés. `thenBy` suit, avec ses propres sens. Le `ORDER BY` est choisi à l'exécution parmi
  des fragments écrits par le générateur (le texte reçu n'entre jamais dans la requête) et nomme la colonne elle-même : son index
  sert, ce qu'un `CASE` dans le tri empêcherait. Se pagine par `offset`, pas par `cursor`. `E_SQL_ORDER_FROM`.
- **Pagination** (une liste, avec `limit`, la plus grande page) : `limitFrom` (taille demandée par le flux, ramenée entre 1 et
  `limit` ; absente, c'est `limit`), `offset` (lignes sautées, plafonné à 1 000 000) **ou** `cursor` (pagination par clé : une valeur
  par clé de tri, celles de la dernière ligne de la page précédente ; une valeur absente, donc un champ optionnel, lit la première
  page ; la comparaison est développée clé par clé, elle accepte des sens différents). Un curseur exige des colonnes de tri non
  nulles (`E_SQL_CURSOR_NULLABLE`) et une valeur par clé (`E_SQL_CURSOR_ARITY`) ; `W_SQL_CURSOR_NOT_UNIQUE` avertit quand le tri
  ne désigne pas une ligne (mettre la clé primaire en dernier), sinon des lignes ex æquo peuvent être sautées ou répétées entre deux
  pages. Une date qui est une clé du curseur est rendue à la microseconde dans ce select (`2026-01-01T00:00:00.123100Z`, partout
  ailleurs à la milliseconde) : c'est la précision de la colonne, et un curseur coupé à la milliseconde saute ou répète les autres
  lignes de cette milliseconde. Le client la redonne telle quelle (un `Date` JavaScript la recoupe). **Filtre calculé** (`filter`, select, count, aggregate) : une expression booléenne ajoutée au `WHERE`, qui compare par
  exemple deux colonnes ; dans un select elle peut nommer le `field` d'un champ calculé ou d'un agrégat par ligne, alors
  réécrit dans le `WHERE` (sous-requête corrélée). La page et `totalBind` voient les mêmes lignes. Un nom qui désigne à la
  fois une colonne et un tel champ est refusé. Le filtre sur un agrégat calcule celui-ci pour chaque ligne candidate :
  restreindre d'abord avec `where`. Trois variables optionnelles : `totalBind` (int64, nombre de lignes qui correspondent, hors page : une seconde requête),
  `moreBind` (bool, une ligne suit : on lit une ligne de plus que la page) et `lastBind` (la dernière ligne de la page, typée par
  le schéma `into` : c'est d'elle que le flux tire le curseur suivant). Un offset avec un curseur est `E_SQL_PAGE_CONFLICT`,
  une page sans liste ni `limit` est `E_SQL_PAGE_NEEDS_LIMIT`.
  **`op: count`** : `SELECT count(*)` seul, sans lire de ligne, dans `bind` (int64). Mêmes conditions et jointures qu'un select, avec les
  règles de chaque table (tenant, suppression douce) ; colonnes, `into`, `many`, tri et `limit` sont refusés (`E_SQL_COUNT_ROWS`), la
  pagination aussi (`E_SQL_JOIN_OP`). Sans variable : `E_SQL_BIND`.
- Codes des jointures : `E_SQL_JOIN_OP` (un `insert`, `update` ou `delete` n'a ni jointure ni page), `E_SQL_JOIN_TABLE`,
  `E_SQL_JOIN_DUPLICATE`, `E_SQL_JOIN_ON`, `E_SQL_JOIN_TYPE` (colonnes de types différents), `E_SQL_COLUMN_CLASH` (deux colonnes
  donnent le même champ).
- Vérifié sur le code généré avec PostgreSQL 16 : jointure à gauche (un auteur supprimé ou d'un autre tenant donne `null`, le
  post reste), jointure interne, `IN`, décalage, tri `DESC` puis `ASC`, trois pages de curseur sans doublon ni trou avec total et
  « page suivante », jokers échappés, bornes (0 donne une ligne, une taille énorme donne `limit`), isolation de deux tenants.
  Non vérifié : de gros volumes (aucun index n'est créé pour un tri ou une jointure : c'est à l'auteur, dans la vue Tables).

**Réponses imbriquées et agrégées** (une lecture `select` « vers un schéma », ou `op: aggregate`). Tout ce qui suit est
typé de la colonne au champ, sans *Code Rust* ; la vitrine le montre (`sample::add_nested_reads` : `GET
/tenant/purchase-orders` et `GET /tenant/purchase-orders/{id}`).

- **Sous-objet par ligne** : le nom de champ d'une colonne (`columnAs`) peut être un **chemin** dans le schéma `into` :
  `{"suppliers.code": "supplier.code"}` remplit le champ `code` du champ `supplier` (un schéma), sur autant de niveaux que le
  schéma en a. Les colonnes viennent d'une table jointe ou de la table du bloc (un groupe de colonnes). Tous les champs du schéma
  imbriqué sont à remplir (`E_SQL_INTO_FIELD` dit lequel manque, ou lequel n'a pas le type de sa colonne). Quand toutes les
  colonnes d'un sous-objet viennent d'une même table **jointe à gauche**, le champ doit être optionnel et vaut `null` sans
  correspondance (la présence est lue sur la colonne de la jointure, pas devinée d'après des colonnes nulles) ; sinon ce sont ses
  champs qui doivent accepter l'absence. En JSON, un champ schéma absent s'écrit `null`, il n'est pas omis.
- **Champs calculés** (`computed` : `[{field, expr}]`) : une expression SQL typée (`SqlExpr`, `kind`) : `column`, `value` (une
  valeur du flux, passée en paramètre, ou `now`), `arith` (`add`, `sub`, `mul`, `div` sur deux nombres du même type), `compare`,
  `and` (`all`), `or` (`any`), `not`, `isNull`, `case` (`cases: [{when, then}]`, `otherwise`), `coalesce` (`args`) et `bucket`
  (une date ramenée au jour, à la semaine ou au mois d'un fuseau : `unit`, `timeZone`, texte `AAAA-MM-JJ`). Un littéral prend le
  type de l'autre côté. Une expression qui peut être nulle demande un champ optionnel (`coalesce` l'évite). `E_SQL_EXPR` dit
  ce qui ne se type pas ; le Rust brut y est refusé.
- **Agrégats par ligne** (`aggregates` : `[{field, func, table, on, expr?, filter?, where?}]`) : `count`, `sum`, `min`, `max`,
  `avg` sur les lignes d'**une autre table** rattachées à la ligne (`on` : colonne de la ligne, `refColumn` de la table comptée),
  avec un filtre (`filter`, une `SqlExpr` booléenne sur la table comptée : `received_qty >= ordered_qty`) et une valeur
  (`expr` : `ordered_qty * unit_price`). Ce sont des sous-requêtes corrélées dans la même requête : pas de produit cartésien
  entre deux agrégats, pas de requête par ligne. `count` donne un int64 ; `sum` le type de sa valeur, 0 sans ligne ; `avg` un
  double ; `min`, `max` et `avg` sont nuls sans ligne (champ optionnel). `E_SQL_AGG_TABLE` (la table est déjà dans la requête),
  `E_SQL_AGG_ON`, `E_SQL_AGG_FUNC`.
- **Sous-liste par ligne** (`children` : `[{field, table, on, columns, columnAs, joins, where, orderBy, descending, thenBy, limit,
  computed, aggregates, children}]`) : un champ liste d'un schéma, rempli par les lignes d'une table enfant, elles-mêmes avec
  jointures, sous-objets, champs calculés, agrégats et sous-listes. Le générateur lit les enfants de **toute la page en une
  requête** (`WHERE clé = ANY($1)`, puis distribution par clé en mémoire) : une liste de N lignes avec une sous-liste coûte deux
  requêtes, pas N + 1 ; une page vide n'en lit aucune. Le lien est une seule paire de colonnes de type simple
  (`E_SQL_CHILD_ON`). `limit` garde au plus n lignes **par parent**, les premières dans l'ordre de `orderBy` (`ORDER BY …
  LIMIT n` sous une ligne unique ; sous une liste, `CROSS JOIN LATERAL` sur les clés distinctes, toujours en une requête) ;
  sans `limit`, tout est lu. `limit` à 0 ou sans `orderBy` : `E_SQL_CHILD_LIMIT`.
- **Verrou** (`lock`, sur un `select`) : `share` écrit `FOR SHARE`, `update` écrit `FOR NO KEY UPDATE`. Les lignes lues ne
  sont plus modifiées ni supprimées par une autre transaction jusqu'au commit du handler : de quoi copier une colonne d'une
  ligne parente dans les lignes écrites ensuite. Une transaction qui attendait le verrou relit la version validée. Seules les
  lignes de `table` sont verrouillées (`OF` avec des jointures), ni celles des jointures, ni les sous-listes (`children`), ni
  les lignes comptées par les agrégats ; aucune ligne lue, aucun verrou (l'absence d'une ligne n'est pas protégée). Qui va
  écrire la ligne lue prend `update` d'emblée : deux `share` puis deux écritures s'interbloquent. `E_SQL_LOCK_OP` hors d'un
  `select`.
- **`op: aggregate`** : `measures` (`[{field, func, expr?, filter?}]`) sur les lignes du bloc (mêmes conditions et jointures
  qu'un select). Sans `groupBy` : **une ligne** vers le schéma `into` (`count/countDistinct/sum/min/max/avg` globaux ;
  `countDistinct` compte les valeurs différentes de `expr`, sans les nulls, en `int64`). Avec `groupBy`
  (`[{field, expr}]`) : une **liste** (`many`, une ligne par groupe, triée par ses clés), ou, avec `dictionary: true`, un
  **dictionnaire** clé → valeur (une clé, une mesure qui n'est jamais nulle) dans une variable `map<string, V>`. Un regroupement
  par jour d'un fuseau est une clé `bucket`. `E_SQL_AGG_MEASURES`, `E_SQL_AGG_MANY`, `E_SQL_AGG_ROWS` (ni colonnes ni tri ni
  page), `E_SQL_AGG_DICTIONARY`, `E_SQL_AGG_OP` (ces champs hors d'un `aggregate`).
- **Types lus** : une colonne `jsonb` remplit un champ **JSON libre** (`{"kind":"json"}`, rendu tel quel dans la réponse) ou une
  **liste de valeurs simples** (un tableau JSON ; autre chose donne une liste vide) ; une clé `bigint` reste un nombre JSON.
- **Les règles de chaque table tiennent partout** : `tenantColumn` et `softDelete` sont posés par le générateur sur la table
  du bloc, dans le `ON` de chaque jointure, dans chaque agrégat par ligne et dans la requête de chaque sous-liste (et ses propres
  jointures). `E_TENANT_SCOPE` si la variable du tenant manque.
- Codes d'usage : `E_SQL_SHAPE_INTO` (une lecture en forme remplit un schéma), `E_SQL_SHAPE_OP` (un `select` seulement).
- Vérifié sur le code généré avec PostgreSQL 16 (`scripts/verify-nested-reads.sh`, 24 contrôles sur les requêtes telles que
  le générateur les écrit) : sous-objet d'une jointure interne, `null` d'une jointure à gauche sans correspondance ou dont la
  correspondance est d'un autre tenant, compteur, compteur filtré et somme d'un produit par ligne dans le tenant, booléen et
  valeur par cas, JSON libre, liste depuis `jsonb`, page et total, enfants de toute la page en une requête et jamais ceux d'un
  autre tenant, dictionnaire, jours de Paris (23 h 30 UTC est le lendemain), mesures sur aucune ligne (zéros, maximum nul).
  Non vérifié : de gros volumes (un index sur la colonne du lien d'une table enfant est à l'auteur), et le service entier
  lancé derrière HTTP sur ces deux routes (le code généré compile, ses requêtes sont celles vérifiées).
- Pas encore : `HAVING`, jointure d'une table à elle-même, `limit` par parent dans une sous-liste.

Les requêtes sont paramétrées (`$1`, `$2`…) : aucune valeur n'est collée dans le SQL. Techniquement, la ligne lue par un
bloc est un message dérivé (`OrdersRowH6`) que `Project::with_sql_rows` ajoute au projet avant la validation et la
génération ; il n'est jamais écrit dans un fichier projet ni dans le `.proto`.

### Mots de passe et jetons

Six étapes lient une variable à partir d'un secret. Elles appellent le module fixe `eda_runtime::crypto`, livré dans le
workspace généré (avec ses propres tests : `cargo test -p eda-runtime`), et valent dans tous les handlers.

- **Hacher un mot de passe** (`hashPassword`) : argon2id, en `spawn_blocking` (il est lent exprès et gèlerait sinon les
  autres requêtes du runtime). La variable est la chaîne `$argon2id$…` à stocker. Au-delà de 1 024 octets, la requête est
  refusée en 400 avant tout calcul : un mot de passe gigantesque serait un déni de service.
- **Vérifier un mot de passe** (`verifyPassword`) : une variable `bool`. Le hash enregistré peut être absent (compte
  inconnu, littéral `null`) : la vérification tourne alors contre un hash factice et répond faux, donc elle prend le même
  temps qu'un vrai refus et le délai ne révèle pas quels comptes existent. Un texte qui n'est pas un hash ne correspond jamais.
- **Jeton aléatoire** (`randomToken`) : 256 bits en 64 caractères hexadécimaux.
- **Empreinte SHA-256** (`sha256`) : 64 caractères hexadécimaux. Un jeton est déjà très aléatoire, un hash rapide suffit :
  on stocke l'empreinte, jamais le jeton.

- **Chiffrer** / **Déchiffrer** (`encrypt`, `decrypt`) : AES-256-GCM, pour ce qui est stocké au repos (un secret TOTP, un
  jeton d'API). Le résultat est `hex(nonce ‖ texte chiffré ‖ étiquette)` : le nonce est **aléatoire à chaque appel**, donc le
  même texte ne donne jamais deux fois le même résultat. La clé fait 32 octets, en 64 caractères hexadécimaux, dans la
  variable d'environnement `keyEnv` (`E_KEY_ENV`) : **le service ne démarre pas** si elle manque ou si elle est mal formée. Une
  clé différente, une valeur tronquée ou la moindre altération (nonce, texte ou étiquette) est une erreur interne : ce qui est
  stocké n'a pas été écrit par ce service, ou a été modifié. Le format est celui d'AES-GCM : le runtime déchiffre un texte
  scellé par une autre implémentation (vérifié avec la bibliothèque `cryptography` de Python). Il n'y a pas de rotation de clé :
  changer la clé rend illisible ce qui a été chiffré avec la précédente.

- **Jetons d'accès (JWT)** : `signJwt` émet un access token signé en **Ed25519 (EdDSA)**, vérifiable sans base de données.
  Les claims sont ceux de l'auteur (`sub`, `tid`, `roles`… : texte, nombre, booléen ou liste, chacun avec son type) ;
  `iss`, `iat` et `exp` sont posés par l'étape et ne peuvent pas être surchargés, et `sub` est obligatoire (`E_JWT_NO_SUB`).
  La graine fait 32 octets (64 caractères hexadécimaux) dans la variable d'environnement indiquée, et le service ne démarre
  pas sans elle.
  - `verifyJwt` (routes seulement) lit le jeton d'une expression, souvent un champ lu de l'en-tête `Authorization`
    (`bearer` en retire alors le mot `Bearer`) ou d'un cookie (voir *En-têtes et cookies*). Il
    **impose l'algorithme** : ni `none`, ni HS256 signé avec la clé publique. Émetteur, expiration (5 s de tolérance) et `sub`
    sont vérifiés ; la clé est choisie par le `kid` du jeton. Tout refus est le même `401 invalid token`, sauf si
    `otherIssuer: {issuer, status, message, code?}` est posé : un jeton valide (signature, expiration, `sub`) d'**cet autre
    émetteur** (jeton restreint, ex. changement de mot de passe) répond alors `status` + `{code, message, error}`. Les claims sont lus
    comme un **schéma API** que l'auteur déclare (`AccessClaims` : `sub`, `roles`…) : ils sont ensuite typés dans les étapes
    suivantes (`claims.roles`). Un claim absent prend la valeur par défaut de son champ ; un claim d'un autre type est un 401.
  - Les clés viennent soit **des graines de ce service** (il vérifie ce qu'il signe), soit du **JWKS du service qui signe**,
    dont l'URL (`http://…`, en réseau interne) est lue dans une variable d'environnement : elle est chargée une fois, puis de
    nouveau quand un jeton nomme un `kid` inconnu (une rotation), au plus toutes les 10 secondes pour qu'un flot de `kid`
    inventés ne fasse pas charger sans fin. Pas de TLS dans ce client. Troisième source, **un topic** (`source: { kind:
    "topic", topic }`) : voir « Clés publiées sur un topic » ci-dessous.
  - `jwks` publie les clés publiques dans une variable du schéma API `Jwks` (une liste de `Jwk` : `kty`, `crv`, `alg`, `kid`, `x`),
    que l'éditeur crée au besoin ; une route publique la sert, par exemple `GET /.well-known/jwks.json`. Jamais de paramètre
    privé. La première graine signe : pour une **rotation**, on met la nouvelle en premier et on garde l'ancienne publiée
    jusqu'à l'expiration de ses jetons. Le `kid` dérive de la clé publique, donc il est le même sur toutes les instances.
    Cette route n'a pas à être publique : marquée **interne** (voir « Routes internes »), seuls les services de la pile la lisent.
  - **Clés publiées sur un topic** : `jwksPublish: { topic, keyEnvs }` sur le service qui signe (inspecteur, « Clés des
    jetons (JWKS) » : cocher trouve le topic qui porte des clés ou le crée avec ses deux schémas, `PublishedJwks` et
    `PublishedJwk`, une partition). Le service publie son JWKS **au démarrage puis toutes les `JWKS_PUBLISH_EVERY_SECS`**
    (300 par défaut : un topic qui oublie ses vieux enregistrements les contient toujours), hors outbox (rien à voir avec une
    transaction), enregistrement indexé par le nom du service. L'événement est celui du topic, en protobuf comme tout
    événement : `keys`, une liste d'un schéma aux textes `kty`, `crv`, `alg`, `kid`, `x` (`E_JWKS_TOPIC_SCHEMA` sinon) ; le
    service doit être producteur du topic (`E_NOT_PRODUCER`). Les graines publiées sont vérifiées au démarrage.
    Côté vérification, `verifyJwt` avec la source `topic` : chaque instance lit le topic **depuis son début, sans groupe de
    consommateurs** (partitions assignées à la main, rien n'est acquitté), garde en mémoire les dernières clés de chaque
    publieur, et suit les publications. Vérifier un jeton n'appelle personne ; une rotation arrive dès que le publieur
    redémarre avec ses nouvelles graines. **L'historique est lu jusqu'au bout avant d'être appliqué** : une clé retirée
    n'est jamais ré-acceptée, pas même l'instant d'un démarrage. Tant qu'aucune clé n'est arrivée, un jeton reçoit un `503`
    avec `Retry-After` (pas un `401` : le jeton est peut-être bon). Personne ne publie sur le topic : `W_JWKS_TOPIC_NO_PUBLISHER`.
    Plusieurs services peuvent publier sur le même topic ; les clés de l'un ne remplacent pas celles de l'autre. Vérifié
    contre un Kafka réel : publication, lecture, rotation, lecteur qui démarre tard.
  Vérifié sur le code généré, avec PostgreSQL : connexion (limite de débit, hash lu en base, vérification, cookie, jeton),
  `/whoami` avec le jeton, JWKS qui vérifie le jeton sans la graine ; jeton altéré, absent ou invalide, mauvais mot de passe et
  compte inconnu donnent des réponses identiques. Le jeton lu dans `Authorization: Bearer` ou dans le cookie `access_token`
  est accepté (casse du schéma et de l'en-tête indifférente, cookies répartis sur plusieurs en-têtes) ; le même jeton glissé
  dans la query string, ou un en-tête sur la route qui lit le cookie, donne un 401.

- **Second facteur (TOTP)** : quatre étapes pour une application d'authentification (RFC 6238 : HMAC-SHA1, 6 chiffres, pas de
  30 s, ce que lisent toutes les applications). Le runtime les implémente lui-même (`totp.rs`) et reproduit les vecteurs de test
  du RFC.
  - `totpGenerate` tire un secret de 160 bits et le **chiffre** (AES-256-GCM, clé en variable d'environnement, vérifiée au
    démarrage) : il faut pouvoir le relire pour vérifier un code, donc jamais de hachage. La variable reçoit le schéma API
    `TotpSetup` (que l'éditeur crée) : `sealed` à stocker, `otpauth_url` dont le client fait le QR code, `secret` en base32 pour la
    saisie manuelle. Les deux derniers ne sont jamais conservés. L'émetteur ne contient pas de deux-points
    (`E_TOTP_ISSUER`).
  - `totpVerify` (routes seulement, `E_TOTP_OUTSIDE_ROUTE`) accepte le code du pas précédent, courant ou suivant, compare **tous**
    les pas en temps constant et ignore les espaces saisis. **Anti-rejeu** : un code n'est accepté que pour un pas plus récent que
    le dernier accepté du compte, enregistré par une seule instruction SQL atomique dans la transaction du handler (table
    `totp_steps`, créée avec le schéma du service) : deux requêtes simultanées avec le même code ne passent pas toutes les deux, et
    un échec de la route annule l'enregistrement. Code faux, rejoué, mal formé, compte sans secret : le même `401 invalid code`.
    La limite de tentatives est un `rateLimit` placé avant (la vitrine : 5 par 15 minutes et par compte).
  - `recoveryCodes` émet 1 à 20 codes `XXXXX-XXXXX` (10 caractères base32, 50 bits) et efface ceux du compte ; la variable est une
    liste de textes, à montrer une fois. Seules leurs empreintes, **salées par compte**, sont stockées (table `recovery_codes`).
    `recoveryCodeUse` (routes seulement) en dépense un, saisi avec ou sans tiret, en majuscules ou non : une instruction
    `UPDATE … WHERE used_at IS NULL`, donc il ne sert qu'une fois même présenté deux fois en même temps. Un code inconnu, dépensé
    ou d'un autre compte : le même 401.
  Vérifié sur le code généré avec PostgreSQL : le code calculé par Python (bibliothèque standard seule) est accepté, le même code
  rejoué est refusé, comme un code faux ou un compte inconnu (réponses identiques) ; la base ne contient ni le secret ni les codes
  de récupération en clair ; huit requêtes simultanées avec le même code n'en laissent passer qu'une ; la sixième tentative d'un
  compte est un 429.

- **Passkeys (WebAuthn)** : quatre étapes, deux requêtes pour s'enregistrer et deux pour se connecter (routes seulement,
  `E_PASSKEY_OUTSIDE_ROUTE`). Le navigateur fait le travail cryptographique, le runtime (`webauthn.rs`, sur `webauthn-rs`)
  vérifie. Le domaine (RP ID) et l'origine viennent de la variable d'environnement `APP_URL` (et `APP_NAME` pour le nom
  affiché), la même que celle des liens des e-mails : le service ne démarre pas sans elle (`check_config`), sauf à nommer
  l'origine par requête (voir « Plusieurs frontends »).
  - `passkeyRegisterStart` (compte déjà authentifié : le prendre d'un jeton vérifié, `claims.sub`, jamais du corps) et
    `passkeyLoginStart` remplissent le schéma API `PasskeyChallenge` (créé par l'éditeur) : `state_id`, à rendre à l'étape de
    fin, et `options`, le JSON de `navigator.credentials.create` ou `.get`. Un appareil déjà enregistré par le compte est exclu.
  - `passkeyRegisterFinish` et `passkeyLoginFinish` reçoivent l'identifiant du défi et la réponse du navigateur (son JSON,
    transmis comme un texte). L'état du défi est gardé 5 minutes dans `webauthn_states` et **consommé par un seul
    `DELETE … RETURNING`** : un défi se termine une fois, une réponse ne se rejoue pas ni contre un autre défi. Un défi
    d'enregistrement n'est consommé que par le compte pour lequel il a été émis. La clé d'un appareil (`credential_id`,
    unique dans toute la table `webauthn_credentials`) ne peut être que sur un compte. La fin d'enregistrement refuse en
    `400 invalid passkey`, la fin de connexion en `401 invalid passkey` (même réponse faux, rejoué, expiré ou mal formé) ;
    elle donne le compte du défi, auquel on signe un jeton, et tient à jour le compteur de signature. `onFail { publish?, fail? }`
    sur `passkeyLoginFinish` garde une trace du refus et choisit la réponse, comme sur `totpVerify`. L'événement est validé avec la
    consommation du défi : une réponse refusée ne se retente pas sur le même défi (sans `publish`, le refus annule sa
    consommation). Le compte n'est pas connu à ce moment-là : `bind` ne s'y lit pas.
  - Un compte sans passkey reçoit un 401 au début de connexion, ce qui révèle qu'il n'en a pas : à protéger par un
    `rateLimit` (la vitrine : 10 par 15 minutes).
  - **Connexion sans identifiant (passkey « découvrable »)** : `passkeyLoginStart` **sans `account`**. Le défi ne nomme
    personne (pas d'`allowCredentials`, vérification de l'utilisateur exigée, `mediation: "conditional"` pour le
    remplissage automatique ; un bouton marche aussi) : l'appareil propose ses passkeys pour le site. La fin de connexion est
    la **même étape** `passkeyLoginFinish`, qui reconnaît le cas au type d'état (`discover`, sans compte). Le compte est celui
    **pour lequel la passkey a été stockée** (retrouvée par `credential_id`), jamais ce que dit le client : son `userHandle`
    ne sert qu'à recouper (il doit être celui du compte de la passkey, sinon 401) et la signature est vérifiée avec la clé
    stockée. Un défi de l'un ne termine pas l'autre. Même `401 invalid passkey` pour tout refus, un `credential_id` inconnu
    compris, donc rien ne dit si une passkey existe. Comme il n'y a pas de compte sur lequel compter les essais, le
    `rateLimit` se fait sur le client (la vitrine : l'en-tête `X-Forwarded-For`, fiable derrière un proxy qui le fixe) ; chaque
    début garde un état cinq minutes, nettoyé au début suivant.
  - L'enregistrement demande `residentKey: "preferred"` (options modifiées après la bibliothèque, qui n'en demande aucune) : sans
    cela un appareil peut créer une clé qu'il ne sait pas proposer sans compte. « Préféré » et non « exigé » : un appareil qui
    ne peut pas s'enregistre quand même, mais ne sera pas retrouvé sans compte. Les passkeys déjà enregistrées avant ce
    changement ne sont découvrables que si l'appareil les avait créées ainsi (les clés des gestionnaires de mots de passe et
    des téléphones le sont en général ; une clé de sécurité matérielle non).
  - **Plusieurs frontends (sous-domaines)** : par défaut le RP ID et l'origine sont ceux d'`APP_URL`, donc un seul frontend.
    Pour en servir plusieurs, deux ajouts, indépendants :
    - **Origine par requête** : les quatre étapes ont un champ optionnel `appUrl` (une expression, évaluée à chaque requête, par
      exemple depuis un en-tête qui nomme le frontend). Elle n'est acceptée que si elle est `APP_URL` ou figure dans la variable
      d'environnement **`WEBAUTHN_ALLOWED_ORIGINS`** (origines séparées par des virgules, comparées exactement : schéma, hôte et
      port ; un chemin est ignoré) ; sinon `400 invalid passkey` (au début, et à la fin d'un enregistrement), `401` à la fin
      d'une connexion. Pas de joker : une origine arbitraire ne peut pas être choisie par le client. **L'origine d'un défi est
      gardée avec lui** (colonne `webauthn_states.origin`, ajoutée par `ADD_STATES_ORIGIN` aussi sur une table existante) et la
      fin vérifie la réponse contre celle-là ; un `appUrl` à la fin qui en nomme une autre est refusé, et sans `appUrl` à la fin
      c'est celle du début. Un défi d'avant la colonne (origine vide) vaut `APP_URL`.
    - **Origines liées, un seul RP ID** : **`WEBAUTHN_RP_ID`** fixe le domaine parent (`exemple.fr`). Toutes les origines
      (`APP_URL` et la liste) doivent alors en être ou en dépendre (`check_config` refuse sinon, au démarrage), et la réponse d'un
      appareil est acceptée de n'importe laquelle : une passkey créée sur `exemple.fr` sert sur `app.exemple.fr`, et
      inversement. Un hôte dépend du RP ID à une frontière de label (`badexemple.fr` n'est pas sous `exemple.fr`).
      Sans `WEBAUTHN_RP_ID`, chaque origine demandée est son propre RP ID (ses passkeys ne servent pas ailleurs).
    Vérifié avec l'authentificateur logiciel et PostgreSQL : origine refusée, origine gardée avec le défi, fin avec une autre
    origine refusée, passkey créée sur `admin.exemple.fr` et utilisée depuis `app.exemple.fr`, réponse signée pour une origine
    hors liste refusée.
  - La fonctionnalité Cargo `webauthn` du runtime (qui apporte OpenSSL) n'est activée que dans le `Cargo.toml` des services
    qui ont une étape passkey ; `webauthn-tests` ajoute l'authentificateur logiciel des tests.
  Vérifié avec un authentificateur logiciel (vraies signatures, sans navigateur) puis sur le code généré avec PostgreSQL :
  enregistrement puis connexion, jeton d'accès valide pour le bon compte ; défi rejoué, jeton d'un autre compte, compte sans
  passkey, JSON invalide : refus ; la onzième tentative d'un compte est un 429.
  La connexion découvrable est vérifiée de la même façon (avec PostgreSQL, l'appareil logiciel étant complété côté client de
  test : il ne choisit pas seul une clé et ne rend pas de `userHandle`, ce que fait un vrai appareil) : deux appareils
  reconnus chacun pour son compte, défi à usage unique, réponse refusée contre un autre défi, `userHandle` d'un autre
  compte, clé d'un autre compte revendiquée avec une signature qui n'est pas la sienne, passkey inconnue, JSON invalide :
  401 chaque fois ; le test échoue si le recoupement du `userHandle` est retiré. **Pas essayé avec un vrai navigateur.**

<a id="documents-pdf"></a>
- **Documents PDF** : une facture, un avoir, un devis ou un bon de livraison se construit **bloc après bloc**, de haut en
  bas, comme le flux se lit. Les pages se coupent toutes seules.
  - `pdfDocument` commence un document et lui donne un nom (`bind`, par exemple `doc`) : format (`a4`, `a5`, `letter`),
    `landscape`, marges (`marginMm`, 40 au plus), `title` (le nom que le lecteur PDF affiche), `footer` (un texte au pied
    de **chaque** page, centré, en petit : les mentions légales) et `pageNumbers` (`1 / 3`). Les autres étapes nomment ce
    document dans `doc`. Un document n'est pas une valeur : aucune expression ne le lit, il ne masque aucune variable
    et vit dans la liste d'étapes où il commence (une étape d'une condition ou d'une boucle placée dessous peut y ajouter ;
    un document commencé dans une branche n'existe plus après elle). Plusieurs documents peuvent coexister sous des noms
    différents.
  - `pdfText` : un paragraphe sur la largeur de la page (`size` en points, `bold`, `italic`, `align`, `color` en
    `#rrggbb`), coupé entre ses mots et à chaque `\n`. Un texte vide n'ajoute rien.
  - `pdfColumns` : deux textes côte à côte, chacun dans sa moitié de page (le vendeur et le client).
  - `pdfTable` : une ligne par élément d'une liste (`rows` ; `item` nomme l'élément dans les valeurs des colonnes). Chaque
    colonne a un titre, une valeur simple (`line.label`, `formatCents(line.total_cents, "fr")`), un alignement et une part
    de la largeur (`weight`). L'en-tête est **répété en haut de chaque page**, une ligne n'est jamais coupée entre deux
    pages, et l'en-tête ne reste jamais seul en bas d'une page.
  - `pdfFields` : des lignes `libellé = valeur` dans un bloc d'un côté de la page (`Total HT`, `TVA 20 %`, `Total TTC`) ;
    `boldLast` met la dernière en gras sous un trait.
  - `pdfImage` : un logo ou une signature, **PNG ou JPEG en base64** (ce que lit `objectGet`), large de `widthMm` ; la
    transparence d'un PNG est gardée. Une image illisible fait échouer le flux (500, journalisé).
  - `pdfSeparator` : un espace, un trait sur la largeur, ou un saut de page.
  - `pdfRender` : la variable reçoit le fichier en **base64**, la forme que `objectPut` stocke (type `application/pdf`) et
    qu'une réponse porte. Le document peut encore recevoir des blocs et être rendu de nouveau.
  - **Erreurs à l'édition** : `E_PDF_DOC` (aucun document de ce nom n'est commencé au-dessus, ou le nom est pris),
    `E_PDF_SIZE` (taille de texte hors de 4 à 72 points, longueur ou marge hors limites), `E_PDF_COLOR`, `E_PDF_ROWS` (les
    lignes d'un tableau viennent d'une liste), `E_PDF_COLUMNS` (1 à 12 colonnes, part de 1 à 100), `E_PDF_LINES`,
    `E_PDF_VALUE` (une cellule tient une valeur simple : `default(x, "")` pour une valeur optionnelle).
  - **Limites, dites telles quelles.** Le texte est en Helvetica (normal, gras, oblique), une des polices que tout
    lecteur PDF possède : rien n'est embarqué, et ce qui s'écrit est l'alphabet latin d'Europe de l'Ouest
    (Windows-1252 : accents, `€`, `œ`, `«` `»`) ; tout autre caractère s'écrit `?` (pas de cyrillique, de grec, d'arabe ni
    de CJC). Ce n'est donc **pas du PDF/A** ni du Factur-X (qui demandent des polices embarquées et un XML joint : voir la
    fiche *Facture électronique*). Un document s'arrête à 2 000 pages, une image à 10 Mio et 40 millions de pixels. Une
    route répond le fichier en base64 dans son JSON, ou une URL signée après `objectPut` ; elle ne répond pas encore les
    octets en `application/pdf`.
  - **L'éditeur PDF** (`pages/pdfcanvas.rs`) s'ouvre depuis la carte d'un `pdfDocument` (« Ouvrir l'éditeur PDF »),
    comme l'éditeur de mails s'ouvre depuis un mail. À gauche les blocs du document, de haut en bas (ajouter, monter,
    descendre, retirer) ; au milieu **les pages telles qu'elles seront** ; à droite les réglages du bloc sélectionné
    (le même formulaire que sa carte) et les données d'exemple. Un clic sur un bloc de la page le sélectionne. Le
    document n'a pas de modèle à part : l'éditeur écrit les étapes PDF du flux là où elles sont, et laisse les autres
    étapes en place (monter un bloc l'échange avec le bloc PDF voisin de la même liste d'étapes ; un bloc dans une
    condition ou une boucle se voit sous le titre « Si… » ou « Pour chaque … »).
    - L'aperçu est **mis en page par le module que le service exécute** (`sb_app::pdfpreview` joue les étapes sur
      `sb_codegen::runtime_pdf`, le même fichier `pdf.rs`) : les coupures de ligne, les largeurs de colonne et les sauts
      de page sont ceux du fichier final. Il est *dessiné* par egui, avec la police de l'application et non Helvetica :
      la forme des lettres diffère, leur place non (chaque ligne est ramenée à la largeur qu'Helvetica lui donne).
    - Les valeurs sont des exemples. `input` vaut le JSON du panneau « Données d'exemple », généré depuis le schéma de
      la requête (un texte est `‹nom›`, une liste a trois éléments) et que l'on remplace par une vraie facture pour
      juger la mise en page ; ce JSON n'est pas enregistré dans le projet (il est gardé le temps de la session). Ce que
      le flux lit ailleurs (base, autre service) est un exemple de son type. Une condition n'est pas évaluée : son côté
      « alors » est joué (l'autre quand lui seul ajoute au document). Une opération que l'aperçu ne calcule pas
      s'écrit `‹opération›`, du Rust `‹Rust›`. Une image absente des données est une boîte grise ; un PNG réel est
      montré, un JPEG réel est une boîte grise dans l'aperçu (et lui-même dans le fichier).
    - « Ouvrir le PDF » écrit le **vrai fichier**, avec ces valeurs, et l'ouvre dans le lecteur du bureau.
  - Génération : `eda_runtime::pdf` (source : `templates/runtime/pdf.rs`, avec ses tests), derrière la feature cargo `pdf`
    que seuls les services qui ont une étape PDF activent (elle amène `png` et `flate2`). Aucune étape PDF n'ouvre de
    transaction. L'échantillon `sample::add_invoice_pdf` construit une facture depuis le corps d'une requête.
  - **Vérifié** : les tests du module (mise en page, coupure des pages, en-tête répété, table des objets du fichier) ; une
    facture de 4 pages relue par poppler (`pdfinfo`, `pdftotext`, rendu en image) ; le service généré de l'échantillon
    compile (`cargo check`). **Non vérifié** : l'ouverture dans Acrobat ou un navigateur, l'impression, un JPEG CMJN réel.

- **Classeurs Excel (`xlsxRead`)** : une étape lit **une feuille** d'un `.xlsx` et rend une **liste à plat**, typée par
  un schéma d'API du projet. Elle ouvre le fichier et rien d'autre : reconnaître ce que les cases veulent dire (une
  personne, un poste, un horaire) est le travail du flux qui suit. Routes seulement.
  - **L'entrée** est le fichier en **base64** (`input`), comme un client l'envoie dans une requête JSON et comme
    `objectGet` le rend. `maxBytes` (1 octet à 5 Mio, la limite d'un corps CSV) borne le fichier décodé ; la limite de
    corps de la route est relevée d'autant, pour cette route seulement, comme pour `imageSniff`.
  - **Deux lectures** (`layout`). `table` : la ligne `headerRow` nomme les colonnes (dans n'importe quel ordre, les
    colonnes en trop sont ignorées), chaque ligne suivante qui porte quelque chose est un élément ; un champ prend la
    colonne qui porte son nom JSON, ou celle qu'une entrée de `fields` lui donne
    (`{ "field": "reference", "from": "column", "name": "Référence de la pièce" }`). `crosstab` : `headerRows` lignes
    d'en-tête à partir de `headerRow`, `labelColumns` colonnes de libellés à partir de `labelColumn`, et **un élément
    par case remplie** là où elles se croisent ; `fields` dit ce qui remplit chaque champ : un libellé
    (`"from": "label", "index": 1`), un en-tête (`"from": "header", "index": 2`), le contenu de la case
    (`"from": "value"`) ou sa position (`"from": "cell"`, soit `C3`). La position est ce qui permet de dire à
    quelqu'un « case C3, nom inconnu ».
  - **La feuille et les positions sont des expressions**, pas des valeurs en dur : elles peuvent venir d'un réglage ou
    de la requête, et sont donc vérifiées à l'exécution (`400` hors bornes). Sans `sheet`, la première feuille visible.
  - **Ce qu'une case donne.** Un texte tel qu'il est écrit, sans les espaces du début et de la fin : aucune correction,
    aucun changement de casse. Un nombre, un booléen. Une date `2027-01-04`, une heure `05:25` (`05:25:30` s'il y a des
    secondes), les deux `2027-01-04T05:25`, une durée `25:30`, **sans fuseau** ; un jour écrit en texte reste ce
    texte. Une formule vaut son dernier résultat calculé. Les champs du schéma sont des textes, des nombres ou des
    booléens simples (`E_XLSX_SCHEMA` sinon) ; les **règles** du schéma ne sont pas vérifiées, ce sont celles d'une
    requête.
  - **Cases fusionnées** : la valeur est recopiée sur toutes les cases couvertes dans les en-têtes, les libellés et les
    colonnes d'un tableau (un jour fusionné sur trois horaires vaut pour les trois). Une case fusionnée dans le corps
    d'un tableau croisé compte **une fois par colonne couverte**. Plusieurs lignes de texte dans une case font un seul
    élément, avec le texte entier.
  - **Cases refusées** : une formule sans résultat enregistré, une erreur (`#N/A`), une valeur qui n'est pas du type de
    son champ, un champ obligatoire sans libellé ou sans en-tête. Jamais passées sous silence, toutes rendues d'un
    coup, **50 au plus**, avec la feuille, la case et la raison. `allOrNothing` (défaut) : un `400` qui les nomme.
    `partial` : les autres éléments sont gardés et les cases refusées vont dans `rejectedBind`, une liste de
    `rejectedSchema` (trois textes : `sheet`, `cell`, `message`). Un en-tête illisible est signalé une fois, pas une
    fois par case de sa colonne. Une colonne obligatoire absente d'un tableau refuse le fichier dans les deux modes.
  - **Le fichier vient de l'extérieur, et un `.xlsx` est une archive zip.** Ce qui n'en est pas un est un `400` qui dit
    quoi : `.xls`, classeur protégé par mot de passe, classeur à macros (`.xlsm`), autre archive, fichier abîmé.
    **La taille décompressée est comptée sur les octets réellement lus**, entrée après entrée, et la lecture s'arrête
    à `maxUnzippedBytes` (32 Mio par défaut, 256 au plus) : la taille annoncée par l'archive n'est jamais crue. Les
    cases sont lues **une par une**, jamais en grille : une case oubliée en `XFD1048576` coûte une case, pas dix-sept
    milliards. Au plus `maxCells` cases remplies (200 000 par défaut), et le texte des éléments rendus est borné lui
    aussi. Aucune macro n'est exécutée, aucun lien externe suivi.
  - **Le travail se fait hors du runtime asynchrone** (`spawn_blocking`), avec `maxConcurrent` et `concurrencyGroup`
    comme `hashPassword` : un classeur est décompressé et lu en mémoire.
  - Le module (`runtime/src/xlsx.rs`) est derrière la feature `xlsx`, qui amène `calamine` (MIT) et `zip` : un service
    sans cette étape ne les compile pas. L'échantillon `sample::add_workbook` lit un planning tenu en tableau croisé.
  - **Vérifié** : les tests du module, sur des classeurs fabriqués dans les tests (fusions, dates, formules, archive qui
    se décompresse en 3 Gio, taille annoncée fausse, `.xls`, fichier protégé, fichier abîmé) ; le service généré de
    l'échantillon compile. **Non vérifié** : un classeur écrit par Excel ou LibreOffice, et l'étape derrière une vraie
    requête HTTP.

- **Stockage objet (S3)** : pour les fichiers d'un utilisateur, la photo de profil par exemple, dans un bucket **privé**
  (Garage ou MinIO en développement, AWS en production). Ce qui traverse une étape est du **texte** : le contenu est en
  **base64** (alphabet standard), comme un client envoie un fichier dans une requête JSON et comme la réponse le rend.
  - `imageSniff` (routes seulement) reconnaît **PNG ou JPEG d'après les premiers octets** : le `Content-Type` du client n'est
    jamais cru, puisqu'il décide ensuite du type servi, et il n'y a **pas de SVG** (il peut porter du script). Image vide,
    au-dessus de `maxBytes` une fois décodée (1 octet à 10 Mio), d'un autre type, ou pas du base64 : `400`. Un texte très au-dessus
    de la limite est refusé sans être décodé. La variable reçoit le type (`image/png`). Comme l'image voyage en base64 dans le
    JSON, la limite de corps de la route (2 Mo par défaut chez axum) est relevée à la taille de l'image encodée plus 16 Kio, pour
    cette route seulement : une image de 2 Mio passe, une de 2 Mio + 1 octet est un 400, une de 6 Mio un 413.
  - `objectPut` (corps en base64, 10 Mio au plus, type `type/sous-type`), `objectGet` (la variable est le contenu en base64, ou
    **rien** si l'objet n'existe pas, ce qui n'est pas une erreur) et `objectDelete` (un objet absent n'est pas une erreur). La clé
    ne peut pas être vide, dépasser 1024 octets ni contenir de caractère de contrôle.
  - **Deux façons de servir un fichier.** Par l'API (`objectPut` / `objectGet` : les octets traversent le service, en base64) ou
    **en direct** : l'API vérifie les droits et **signe**, puis le front parle lui-même au stockage ou au CDN placé devant lui,
    si bien que le service reste léger (avatars, historique d'avatars, listes de PDF : N URL signées, zéro octet relayé).
    - `objectPresignGet` : la variable est une URL signée (SigV4) de lecture, valable `expiresSecs` (1 s à 7 jours). L'existence de
      l'objet n'est pas vérifiée (le stockage répond 404 au front) ; la signature est locale, aucun appel au stockage.
    - `objectPresignPut` : la variable est une URL signée d'écriture, sur laquelle le front fait un `PUT`. Le `Content-Type` et le
      `Content-Length` font partie de la signature : `size` (octets, annoncé par le front) est borné par `maxBytes` (1 à 10 Mio, `400`
      sinon) et le stockage refuse tout autre corps. Le type reste la parole du client (pas de reconnaissance par les premiers
      octets comme avec `imageSniff`) : ne pas le servir tel quel dans une page. À la charge du flux : écrire la ligne en base une
      fois l'envoi confirmé par le front (un objet sans ligne est inoffensif).
    - La signature porte l'hôte : `S3_PUBLIC_ENDPOINT` (une URL, vérifiée au démarrage) donne l'adresse que le front atteint, quand
      elle n'est pas celle du service (`S3_ENDPOINT`), par exemple un CDN ; sans elle, l'adresse du stockage.
  - Le nom du bucket est lu dans la variable d'environnement de l'étape, vérifiée au démarrage. `S3_ENDPOINT` (une URL) désigne un
    stockage compatible, adressé **par chemin** ; sans elle, AWS. Les identifiants sont la chaîne standard du SDK
    (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_REGION`, `us-east-1` par défaut avec un endpoint), jamais dans le projet. Rien
    n'est demandé au stockage à la construction du client.
  - Un stockage injoignable est un **503** (le détail reste dans les journaux), pas un 500.
  - **Ordre des écritures** (à la charge du flux) : à l'envoi, l'objet d'abord puis la base (au pire un objet que la prochaine
    écriture remplace) ; à la suppression, la base d'abord puis l'objet (un objet que plus personne ne désigne est illisible,
    une ligne qui pointerait vers rien ne l'est pas).
  - La fonctionnalité Cargo `s3` du runtime (le SDK AWS, lourd à compiler) n'est activée que dans le `Cargo.toml` des services qui
    ont une étape objet ; `s3-tests` ajoute le faux S3 des tests.
  Vérifié avec un **faux S3 sur un port local** : le SDK parle vraiment HTTP, la requête est signée (SigV4) et le test le
  vérifie ; ni Garage ni AWS ne sont testés. Sur le code généré avec PostgreSQL : dépôt d'un PNG (octets identiques, type
  `image/png`), relecture, suppression ; SVG, GIF, texte, vide, 2 Mio + 1 octet : 400 ; 2 Mio exactement : 200 ; stockage arrêté : 503
  sans détail.

- **Appels HTTP sortants** (`httpCall`) : un flux appelle une API externe (Stripe, Twilio, tout service REST) sans une ligne de
  Rust. Tout se règle dans le formulaire de l'étape ; le runtime (`http_client.rs`) fait le reste.
  - **Adresse** : `baseUrlEnv` nomme la variable d'environnement qui contient l'adresse de base (`https://api.stripe.com`,
    éventuellement avec un préfixe : `https://api.twilio.com/2010-04-01/Accounts/AC…`). **Jamais une valeur du flux** : une
    requête ne part pas là où un client l'a choisi (SSRF). Le service refuse de démarrer si la variable manque ou n'est pas une URL
    `http(s)` sans identifiants, requête ni fragment (`check_config`). Les **redirections ne sont pas suivies** (elles enverraient la
    requête, et le secret, vers un autre hôte).
  - **Chemin et paramètres** : `path` commence par `/` ; chaque `{variable}` est une valeur du flux **encodée comme un seul
    segment** (`/` `?` `#` espace sont encodés ; vide, `.` et `..` sont un `400`), donc elle ne peut ni ajouter un segment, ni
    une requête, ni changer d'hôte (le runtime revérifie l'hôte de l'URL construite). Le texte fixe ne contient ni `?`, `#`,
    espace ni segment `..` (`E_HTTP_CALL_PATH`). `query`, `headers` et `body` sont des listes `nom = valeur` (valeur : un champ
    texte, nombre ou booléen du flux, un littéral ; une valeur optionnelle absente n'est pas envoyée). Les en-têtes que l'étape
    possède (`Host`, `Content-Length`, `Content-Type`, `Authorization`, `Idempotency-Key`, `Transfer-Encoding`, `Connection`…) sont
    refusés (`E_HTTP_CALL_NAME`) ; une valeur d'en-tête invalide (CR/LF) est un `400`.
  - **Corps** : `bodyFormat` = `form` (`application/x-www-form-urlencoded`, défaut : ce que Stripe et Twilio attendent ; les
    noms comme `metadata[order_id]` sont acceptés) ou `json` (un objet plat, les nombres et booléens restent ce qu'ils sont). Pas
    de corps sur un `GET`. Limite connue : pas de JSON imbriqué.
  - **Authentification** : `auth` = `bearer` (`Authorization: Bearer <jeton>`), `basic` (utilisateur et mot de passe) ou `apiKey`
    (la clé dans l'en-tête `authHeader`). Les secrets sont lus **dans l'environnement** (`authEnv`, `authPasswordEnv`), à chaque
    appel, vérifiés au démarrage, **jamais journalisés** (ni URL, ni en-tête, ni corps : seulement le statut). Un secret ne part
    jamais en clair en `http://` vers une autre machine que la sienne (`localhost`, `127.*`) : le service ne démarre pas.
  - **Service du projet** (`service`, facultatif) : l'appel va à un service de la pile qui répond en HTTP (les `/mailboxes` d'un
    service mail, une route interne) et non à une API externe. `http://` avec un secret est alors admis, mais seulement vers un
    nom du réseau interne : sans point (`http://mta:8083`), `.svc`, `.svc.cluster.local` ou `.internal` (`check_internal`) ; un
    hôte public ou une adresse IP reste refusé au démarrage. L'infra exportée pose l'adresse dans la variable `baseUrlEnv` ; le
    secret vient du fichier d'environnement, commun aux services. Le service visé doit répondre en HTTP, et la variable ne sert
    qu'à lui (`E_HTTP_CALL_SERVICE`). Limite : ce trafic n'est pas chiffré, le réseau de la pile doit être privé.
  - **Réponse** : `response` est un schéma `api` du projet (`E_HTTP_CALL_RESPONSE` sinon) dans lequel le JSON est lu (les champs
    qu'il ne nomme pas sont ignorés, ceux qui manquent prennent leur défaut), `bind` la variable qui le reçoit, `statusBind` une
    variable `int32` qui reçoit le statut HTTP (`0` : personne n'a répondu). Une réponse 2xx vide donne le schéma par défaut ; une
    réponse 2xx qui n'est pas du JSON attendu est un `502`. La réponse lue est limitée à 5 Mio.
  - **Échec** (hors 2xx, délai dépassé, hôte injoignable, réponse trop grosse) : `onError` = `fail` (défaut) arrête le flux avec
    `errorStatus` (400..=599, 502 par défaut) et `errorMessage` (texte fixe : un 5xx répond un texte générique et garde celui-ci
    dans les journaux), et **la transaction est annulée** ; `continue` laisse le flux lire `statusBind` et décider avec une
    condition (sans `statusBind`, `W_HTTP_CALL_BLIND`). Dans un consumer, un RPC ou une tâche, `fail` fait échouer le traitement
    (reprise du consumer, DLQ).
  - **Réessais** : `retries` (0 à 5) après un délai dépassé, un hôte injoignable, un 429, 502, 503 ou 504, avec une attente qui double
    (200 ms, 400 ms… 5 s au plus) ; jamais après un autre statut (un 402 est une décision, pas un incident). `POST` et `PATCH` ne
    sont réessayés qu'avec une **clé d'idempotence** (`E_HTTP_CALL_RETRY_UNSAFE`) : `idempotencyKey` est envoyée dans
    `Idempotency-Key`, la même à chaque tentative, si bien que le fournisseur ne fait le travail qu'une fois (Stripe). Utiliser une
    valeur stable du flux (la commande), pas un jeton tiré à chaque passage. Twilio n'a pas d'équivalent : pas de clé, donc pas de
    réessai (un SMS envoyé deux fois est deux SMS).
  - **Et la transaction ?** La transaction du flux (`tx`) s'ouvre au premier bloc qui en a besoin : un appel placé avant tout
    accès à la base n'en tient aucune, et placé après des **lectures** non plus : la transaction qui n'a fait que lire est rendue
    avant l'appel (voir « Persistance et outbox »). Placé après une **écriture**, il y attend avec **une connexion du pool**
    prise, et les **verrous de lignes** de tout ce que le flux a déjà écrit. Choix : l'appel reste dans le
    flux (le résultat doit pouvoir décider de ce qui est écrit, et un échec annule tout), mais il est **borné** : `timeoutSecs` de 1 à
    30 s par tentative, et `timeoutSecs × (retries + 1)` au plus 60 s (`E_HTTP_CALL_TIMEOUT`, `E_HTTP_CALL_RETRIES`,
    `E_HTTP_CALL_BUDGET`). Placer l'appel **avant** les écritures : après un bloc qui écrit ou verrouille, `W_HTTP_CALL_AFTER_WRITE` rappelle que
    ces lignes restent verrouillées pendant l'attente. L'inverse existe aussi : si le `commit` échoue après l'appel, l'effet externe
    a eu lieu et ne se défait pas, d'où la clé d'idempotence (le rejeu d'un événement ou d'une requête ne facture pas deux fois).
    Une file d'appels asynchrone (appeler après le commit, avec reprise) n'est pas fournie.
  - La fonctionnalité Cargo `http-client` du runtime (le client `reqwest`) n'est activée que dans le `Cargo.toml` des services qui
    ont cette étape ; `http-client-tests` ajoute le faux serveur des tests.
  - Exemples sans code dans le projet `showcase` (`sample::add_http_calls`) : *Stripe, créer un PaymentIntent* (POST formulaire,
    clé secrète en Bearer, la commande en clé d'idempotence, 2 réessais, arrêt en 502 sinon) et *Twilio, envoyer un SMS* (Basic
    `TWILIO_ACCOUNT_SID` / `TWILIO_AUTH_TOKEN`, formulaire, le statut lu puis une condition : 201 répond, sinon 502 ; le compte est
    dans `TWILIO_API_URL`).
  Vérifié avec un **faux serveur HTTP sur un port local** (12 tests du runtime) : formulaire encodé (un `&` dans une valeur
  n'ajoute pas de paramètre), Bearer, Basic (valeur base64 attendue), clé d'API, JSON typé, `Idempotency-Key` identique à chaque
  tentative, réessais après 503 puis arrêt sur 402, délai dépassé et hôte injoignable (statut 0), redirection non suivie, réponse
  trop grosse, valeur de chemin hostile (`x/../../../admin`) encodée en un segment, en-tête avec CR/LF refusé, vérifications au
  démarrage. Le code généré du projet `showcase` (Stripe et Twilio compris) compile sans avertissement dans l'image de build
  (`cargo check`). **Non vérifié** : un appel réel à Stripe ou Twilio (HTTPS, vraies erreurs), et l'exécution de bout en bout d'un
  service généré (routes qui appellent le faux serveur, avec PostgreSQL et Kafka).

Choix : l'empreinte est du **texte hexadécimal** (colonne `string`), pas un `bytea`, car les flux n'ont pas de type
binaire ; la recherche d'un jeton se fait par `WHERE token_hash = …` dans un bloc SQL, sans étape de comparaison à part.
Le contrôle de longueur et de composition d'un mot de passe est la validation déclarative, pas ces étapes.

### Tâches planifiées

Un service peut avoir des **tâches** (`jobs`) : une période en secondes (de 1 à 30 jours, `E_JOB_INTERVAL`) et une liste
d'étapes. Il n'y a ni requête ni événement : pas de variable `input`, personne à qui répondre (`Répondre`, `Refuser` et
`Limiter le débit` sont refusés). Chaque passage tourne dans sa propre transaction, comme un handler, donc ce qu'il écrit
et ce qu'il publie sont validés ensemble.

- Le premier passage a lieu **au démarrage**, puis toutes les `everySecs` secondes. Si un passage est lent, les passages
  manqués ne sont pas rattrapés en rafale : le suivant attend une période pleine.
- Une erreur est journalisée et ne tue jamais la boucle.
- À l'arrêt du service (quelle qu'en soit la cause, y compris une erreur), les tâches finissent le passage en cours puis
  s'arrêtent.
- **Chaque instance** du service exécute la tâche. Ses étapes doivent donc pouvoir se répéter sans dommage : un `DELETE`
  de ce qui a expiré l'est, pas l'envoi d'un e-mail. Il n'y a pas d'élection d'une instance.

Le module `eda_runtime::jobs` (`spawn_periodic`) est livré dans le workspace généré avec ses tests, joués en temps simulé :
période, arrêt, erreur sans conséquence, pas de rafale de rattrapage. Une tâche se règle dans le panneau du service, section
« Tâches planifiées ».

### Consumers idempotents

Kafka livre **au moins une fois** : après un rééquilibrage ou un échec avant la validation de l'offset, un événement arrive
deux fois ; le relais de l'outbox peut aussi le publier deux fois. Un consumer peut donc désigner le **champ de
l'événement qui l'identifie** (`idempotentOn` : une chaîne, un `uuid`, un `int32` ou un `int64`, ni optionnel ni liste,
`E_IDEMPOTENT_FIELD`). Au début du flow, dans la transaction du handler, l'événement est enregistré dans
`processed_events (consumer, event_id)` avec `ON CONFLICT DO NOTHING` ; si la ligne existait déjà, le flow valide et
s'arrête : l'événement est ignoré.

- Le contrôle et les effets du premier traitement sont **dans la même transaction** : si le handler échoue, l'enregistrement
  est annulé avec le reste et la nouvelle livraison traite l'événement pour de bon. Deux livraisons simultanées ne peuvent pas
  gagner toutes les deux : la seconde attend la première, perd si elle valide, gagne si elle annule (testé sur PostgreSQL).
- **Un traitement sans effet n'attend pas le disque.** Beaucoup d'événements ne changent rien (l'article renommé n'est dans aucune
  ligne) et n'écrivent que leur enregistrement. Le flow note dans `__changed` ce qu'il laisse : une écriture SQL qui a touché au
  moins une ligne, ou un bloc qui agit ailleurs (`publish`, `audit`, `callRpc`, `httpCall`, un objet S3, un événement des
  navigateurs, du Rust brut…). S'il n'a rien laissé, sa transaction, et elle seule, passe en `synchronous_commit = off` avant son
  `COMMIT` (`dedup::commit_without_waiting`) : si PostgreSQL tombe juste après, seul l'enregistrement est perdu, et l'événement
  relivré ne change toujours rien. Un bloc que `trace` (`service.rs`) ne nomme pas garde le commit synchrone ; un flow qui laisse
  toujours une trace n'a pas ce code. Un doublon n'écrit rien : son commit n'a déjà rien à attendre.
- Le champ est choisi par l'auteur, faute d'identifiant d'événement dans le pipeline. Il doit identifier l'**événement**, pas
  seulement l'entité : si deux événements différents portent le même `order_id`, le second serait ignoré.
- La table est créée avec le schéma du service (même s'il n'a aucune table dans la vue Tables), et les événements traités
  sont **oubliés au bout de 7 jours** (purge toutes les heures) : la table ne grossit pas sans fin.
- Les tests d'intégration du module `eda_runtime::dedup` sont livrés dans le workspace généré ; ils demandent une base :
  `EDA_TEST_DATABASE_URL=postgres://… cargo test -p eda-runtime -- --ignored`.

- Un refus dont l'`onFail` publie un événement est **un traitement** pour un consumer idempotent : l'événement publié et
  l'enregistrement partent dans le même commit, et le flow rend `Ok`. Rendre l'erreur enverrait en file d'erreurs un événement
  noté comme traité, que le rejeu sauterait.
- `W_CONSUMER_NOT_IDEMPOTENT` : un consumer sans `idempotentOn` qui fait autre chose qu'écrire dans le journal.

### Reprises et files d'erreurs des consumers

Ce que devient un événement dont le traitement échoue dépend de l'erreur (`eda_runtime::retry::kind_of`, lu dans toute la chaîne
de causes) :

| Erreur | Exemples | Ce que fait le consumer |
| --- | --- | --- |
| **passagère** | base injoignable ou qui démarre, pas de connexion à temps, verrou mortel, `statement_timeout`, `503`/`504`, service appelé par `callRpc` absent ou dont la base est absente, `httpCall` sans réponse ou `429`/`502`/`503`/`504` | la partition est suspendue, l'événement réessayé **sans limite**, au plus 10 s entre deux essais |
| **refus** | illisible (un seul essai), `4xx` d'un `fail` ou d'une vérification, contrainte violée, valeur invalide | trois essais au plus en 1,5 s, puis `<topic>.dlq` |
| **autre** | bogue, erreur interne d'un RPC, `429` d'un quota | `retry.attempts` essais, puis `<topic>.dlq` |

```json
{ "name": "reserver", "topic": "commande.engagee", "idempotentOn": "event_id",
  "retry": { "attempts": 12, "backoffMs": 500, "maxBackoffMs": 60000 } }
```

Ce sont les valeurs par défaut (environ cinq minutes) : l'attente double à chaque échec jusqu'à `maxBackoffMs`, à un cinquième
près. `retry` ne règle que les deux dernières lignes du tableau et le départ de la première ; les essais passagers ne sont pas
comptés contre l'événement. Bornes : 1 à 1000 essais, attente d'une heure au plus (`E_CONSUMER_RETRY`).

- **Ordre.** Seule la partition de l'événement attend (`pause`), les autres avancent. Kafka reste interrogé pendant l'attente :
  le consumer ne sort pas de son groupe, même après `max.poll.interval.ms` (5 min). À un rééquilibrage, l'attente est oubliée et
  le nouveau détenteur reprend à la position validée, donc à cet événement.
- **Kafka absent.** Le client se reconnecte seul et empile une erreur par connexion manquée, dans la même file que les
  événements : `consume()` les lit sans attendre entre elles (`eda_runtime::outage`), donc reprend dès le retour de Kafka. Le
  journal dit la coupure une fois par consumer (`Kafka is away`), la rappelle au plus une fois par minute, et dit sa fin
  (`Kafka is back`) au premier événement lu ou après 45 s sans erreur. Le détail des connexions manquées est au niveau `debug`
  (`RUST_LOG=info,librdkafka=debug`). Les autres erreurs de Kafka (droits, topic absent) restent écrites une à une.
- **Un événement qui échoue par un bogue retient sa partition** le temps de ses essais. Baisser `attempts` si le débit compte
  plus que la patience.
- **En file d'erreurs**, l'événement garde sa clé, ses octets et son `traceparent`, avec les en-têtes `x-origin: consumer`,
  `x-topic`, `x-partition`, `x-offset`, `x-group`, `x-attempts`, `x-error`, `x-failed-at`. `x-error` donne la nature de l'erreur
  (`database error 23503 (constraint …)`, `refused: 409 CODE`), **jamais son texte**, qui peut citer l'événement : le texte est
  dans le journal, sous le même identifiant de trace.

**Mesures** (projet avec un exporteur, voir *Mesures* ; un service qui a un consumer démarre alors `/metrics` même sans étape
mesurée ; le mailer les ajoute aux siennes) : `sb_dlq_messages_total{topic,group}` compte ce que ce processus a mis en file
d'erreurs (`group="outbox"` pour ce que l'outbox n'a pas pu publier), `sb_dlq_waiting_messages{topic,group}` ce qui y attend et
`sb_dlq_oldest_message_age_seconds{topic,group}` l'âge du plus ancien (0 : rien). Les deux dernières sont lues dans Kafka toutes
les 30 s par chaque réplica : prendre leur `max`, pas leur somme.

**Commande** : le binaire du service, avec `KAFKA_BROKERS`, sans démarrer le service ni toucher sa base.

```sh
docker compose exec stock /opt/services/stock dlq list
… dlq show commande.engagee/2/0
… dlq replay commande.engagee/2/0 --dry-run      # puis sans --dry-run
… dlq replay --all --group stock-reserver
… dlq discard commande.engagee/2/0               # réglé sans être rejoué
```

- L'événement est republié sur son topic d'origine avec `x-replay-group` : **les autres groupes le sautent**. Il faut donc que
  tous les services qui écoutent ce topic aient été exportés avec cette version ; un consumer plus ancien le traiterait aussi.
- Rien ne s'efface d'un topic : un événement rejoué ou écarté est réglé par un enregistrement écrit après lui dans la même
  partition (`x-settled`). Il n'y a ni table ni position à garder.
- **Rejeu et idempotence** : l'enregistrement de `processed_events` est annulé avec la transaction qui échoue, donc un événement
  en file d'erreurs n'y est pas et son rejeu le traite. Rejoué deux fois, il ne l'est qu'une.
- Un événement rejoué passe **après** les suivants de sa clé, déjà traités.
- La file d'erreurs a la rétention du broker (7 jours par défaut) : un événement plus vieux est perdu. Alerter sur son âge.

### Service mail (MTA)

Un service peut être **prêt à l'emploi** (`kind: "mta"`, tuile « Service mail » de la palette) : un agent de transfert de
courrier qui transforme des événements Kafka en e-mails. Ce n'est pas du code qu'on dessine : c'est du **code fixe**
(`crates/sb-codegen/templates/mta`, repris tel quel dans le service généré) avec **deux entrées de données** :

1. les **événements envoyés** : ce sont ses `consumers`, chacun avec une règle `mail` à la place des étapes ;
2. les **mails** : `templates`, un par événement (`eventType` = topic), des modèles [Tera](https://keats.github.io/tera/)
   rendus avec les champs de l'événement, tels que déclarés dans son schéma (`{{ name }}`).

Le fixe : file `mail_queue` (verrouillage `FOR UPDATE SKIP LOCKED`, reprises à délai croissant plafonné à 24 h, abandon après
5 essais), worker en parallèle, MIME multipart texte + HTML, **signature DKIM** RSA-SHA256, livraison **SMTP** directe vers le
MX du destinataire ou par un relais (`SMTP_HOST`), serveur SMTP entrant qui reçoit les **rebonds** (DSN) et les rattache au
message par son `Message-ID`, `/health` `/livez` `/readyz`, `/metrics` Prometheus (jeton `METRICS_TOKEN`). Les secrets (clé DKIM,
relais) sont dans l'environnement, jamais dans le projet ; le README généré liste les variables, et `docker-compose.yml` ajoute
Mailpit (SMTP sur 1025, interface sur 8025) pour voir les mails en développement. En envoi direct, le MX vient du domaine du
destinataire, donc d'un tiers : il est résolu et, si une de ses adresses n'est pas publique (`public_address.rs`), il n'est pas
joint (le MX suivant est essayé, puis la file reprend le mail). Le relais, réglé par l'exploitant, peut être interne : c'est lui
qu'il faut pour livrer à un serveur de mail du réseau privé.

**Ce que la base garde.** Un mail livré est supprimé tout de suite. Un mail abandonné (`failed`, `bounced`) reste avec sa cause
(`error`) et la date de l'abandon (`ended_at`), puis `retention.rs` le supprime au bout de `MAIL_RETENTION_DAYS` jours (30), comme
les `bounces` ; une ligne d'avant cette colonne est datée par `next_attempt_at`. La purge passe au démarrage puis toutes les
heures, par lots, et `SKIP LOCKED` laisse chaque réplica prendre les siens. Supprimer une ligne libère sa clé de déduplication :
la rétention doit dépasser celle des topics, d'où un minimum de 8 jours (Kafka garde 7 jours par défaut), refusé au démarrage en
dessous. Une adresse mal formée (destinataire, `Reply-To`) est un échec définitif dès le premier essai.

**La règle d'un événement** (`MailRule`) : le champ qui porte l'**adresse** (facultatif : sans adresse l'événement est ignoré
au lieu d'être une erreur), le champ qui **identifie** l'événement, et quoi faire sans identité (`recipient`,
`topicAndRecipient`, `reject`), éventuellement un champ « entreprise » (l'expéditeur s'affiche `entreprise via <nom>`) et un
champ `Reply-To`. La clé de déduplication est `topic:identité` ; elle est **unique** dans la file : un événement redélivré par
Kafka (au moins une fois) ne part qu'une fois, un autre événement du même topic part. Un événement sans adresse ou sans
identité exigée est refusé, et **parqué sur `<topic>.dlq`** en trois essais au plus au lieu de bloquer la partition. L'événement est lu
comme le JSON de son schéma (les contrats dérivent `serde` pour ces messages), donc un champ `timestamp` n'y est pas encore
permis (`E_MTA_EVENT_FIELD`).

**La boîte mail de l'utilisateur** (`mail.mailbox`, `mailboxOptional`) : un champ de l'événement porte la clé d'une boîte, et
le mail part de l'adresse de cette boîte, par son serveur SMTP, avec authentification (pas de DKIM du service : ce serveur
signe). Les boîtes ne sont pas dans le projet : l'application les définit par `PUT /mailboxes/{key}` (`GET`, `DELETE`,
`GET /mailboxes` ; `Authorization: Bearer $MAILBOX_API_TOKEN`), corps `{email, name, host, port, security: starttls|tls,
username, password}` (`password` omis à la mise à jour = gardé, jamais rendu). Le mot de passe est chiffré en AES-256-GCM
(`MAILBOX_KEY`). Une CRUD et non un topic : un secret publié dans Kafka resterait dans la rétention et les `.dlq`. Sans boîte
pour la clé, le mail échoue pour de bon, ou part de l'expéditeur avec `mailboxOptional`. `security: none` et un port autre que
25, 465, 587, 2525 demandent `MAILBOX_ALLOW_INSECURE=true` (développement). L'hôte vient d'un client : il ne doit pas mener au
réseau interne. `PUT` refuse (400) une adresse privée et un nom sans point ; à chaque envoi, le nom est résolu et, si une de ses
adresses n'est pas publique (`public_address.rs` : privée, loopback, lien-local, CGNAT, métadonnées, IPv4 et IPv6), le mail échoue
pour de bon (`HOTE_INJOIGNABLE`) sans connexion. Sinon la connexion va à l'adresse contrôlée, et le certificat est vérifié sur
le nom. `MAILBOX_ALLOW_INSECURE=true` lève aussi cette règle. Les routes n'existent que si un événement a
`mailbox` ; elles sont sur le port HTTP interne du service, à ne pas publier, et un flux les
appelle par un `httpCall` dont `service` est le service mail.

`POST /mailboxes/{key}/test` (`{to}`) essaie la boîte tout de suite : connexion, chiffrement, authentification et envoi d'un
message court, en 10 s au plus. La réponse est un 200 `{code}` (404 sans boîte, 400 si `to` n'est pas une adresse) : `OK`,
`AUTH_REFUSEE`, `HOTE_INJOIGNABLE`, `TLS_INVALIDE`, `EXPEDITEUR_REFUSE`, `DESTINATAIRE_REFUSE`, `MESSAGE_REFUSE`,
`REFUS_TEMPORAIRE`, `ERREUR_INTERNE`. Le dialogue SMTP est déroulé étape par étape (`mailbox.rs`) : le même refus 550 n'a pas le
même sens à `MAIL`, à `RCPT` ou après le contenu. `mailFailureTopic` (sur le service) nomme le topic où est dit l'**échec
définitif** d'un mail qui devait partir d'une boîte : tout de suite sur un refus 5xx ou une adresse mal formée, après la dernière tentative sinon. Son
événement a les textes `event_id`, `event_type` (le nom du topic), `mailbox` (la clé) et `code` (les mêmes, et
`BOITE_INCONNUE`), et `mail_event` (le topic du mail) s'il le déclare ; ni adresse, ni contenu, ni réponse du serveur. Il est
écrit dans l'outbox par la transaction qui passe le mail en `failed` (`E_MTA_FAILURE_TOPIC`, `E_MTA_FAILURE_SCHEMA`). Un
événement dont le champ `mailbox` est vide échoue sans être dit : il n'y a personne à prévenir. Limites : pas d'OAuth2 (mot de passe ou mot de
passe d'application), et un rebond revient à la boîte de l'utilisateur, pas au service.

**Les étiquettes** (`mail.tags`, `{name, value}` ou `{name, field}`) deviennent des en-têtes SMTP selon `MAIL_TAGS_FORMAT` :
`header` (défaut, `X-Tag: nom=valeur`), `ses`, `mailgun`, `postmark`, `sendgrid`, `brevo`. Les valeurs sont réduites à
`[A-Za-z0-9_-]` ; 10 au plus (`E_MTA_TAG`). Postmark et Brevo n'ont qu'une étiquette : la première.

**Les mails** sont copiés dans la table `mail_templates` **au démarrage** s'ils n'y sont pas encore (`ON CONFLICT DO NOTHING`) :
le worker les relit à chaque cycle, donc un mail modifié **en base** s'applique sans redémarrage et n'est jamais écrasé par
un redéploiement ; un mail ajouté au projet arrive au démarrage suivant. C'est du code et non une migration `sqlx` : un fichier
de migration déjà appliqué ne peut plus changer (son empreinte est vérifiée), alors que les mails du projet changent. Le HTML est
échappé, le sujet et le texte ne le sont pas (`| safe` sur un lien du HTML). Un modèle qui ne compile pas est refusé à la
génération (`E_MTA_TEMPLATE_SYNTAX`), pas au premier envoi.

Validation : un service mail n'a ni RPC, ni route, ni table, ni tâche (`E_MTA_CONTENT`) et un port HTTP (`E_HTTP_PORT`) ; chaque
événement a une règle et pas d'étapes (`E_MTA_RULE`, `E_MTA_STEPS`) dont les champs existent et sont du texte
(`E_MTA_FIELD`, `E_MTA_FIELD_TYPE`) ; un topic n'a qu'un mail (`E_MTA_DUPLICATE_EVENT`) ; chaque événement a son mail et chaque mail son
événement (`E_MTA_TEMPLATE_MISSING`, `E_MTA_TEMPLATE_UNKNOWN`, `E_MTA_TEMPLATE_DUPLICATE`), avec un sujet et un corps. Une règle ou un
mail hors d'un service mail est refusé (`E_MAIL_OUTSIDE_MTA`, `E_TEMPLATE_OUTSIDE_MTA`).

**L'éditeur visuel des mails** (`crates/sb-model/src/maildesign.rs`, `crates/sb-egui/src/pages/mailcanvas.rs`). Un mail peut se
**composer** au lieu de s'écrire : `MailTemplate.design` (optionnel, `design` en JSON) est une liste de **blocs** et des
**réglages** du mail. Blocs : `heading` (niveau 1 à 3), `paragraph` (taille 10 à 32), `button` (libellé, lien, fonds, arrondi),
`image` (adresse, texte alternatif, largeur, lien), `divider`, `spacer`, `columns` (2 ou 3 colonnes, chacune avec ses blocs, sans
colonnes imbriquées) ; chacun a son alignement et ses couleurs (`#rrggbb`, celles des réglages sinon). Réglages : largeur
(320 à 800 px), fond de page, fond du contenu, couleur du texte, police (sans-serif, serif, chasse fixe : ce que tout client a),
pré-en-tête (la ligne vue à côté du sujet) et pied de mail. Les textes portent des **variables** de l'événement, `{{ nom }}`,
insérées depuis une liste des champs de l'événement ; aucune autre syntaxe Tera n'est acceptée (`{%`, `{#`, un `{{` mal formé
sont refusés : `E_MAIL_TEXT_SYNTAX`), donc rien n'est du code.

Le HTML et le texte sont **dérivés** (`render_html`, `render_text`, `MailTemplate::bodies()`), jamais saisis : HTML de tableaux avec
styles en ligne, sans script ni feuille externe (un seul `@media` empile les colonnes sur écran étroit), boutons faits d'un
tableau et d'un lien. Ce qui est tapé est échappé à la dérivation ; les variables restent des `{{ nom }}` que Tera échappe dans
le gabarit `.html` (pas dans le texte ni le sujet, qui reste un champ à part). Le texte brut lit les blocs de haut en bas (titre
de niveau 1 souligné, bouton = « libellé : adresse », séparateur = `----`, pied après `-- `). La génération sème dans
`mail_templates` ce qui est dérivé : le service généré ne sait pas qu'un mail a été composé. Un mail **sans** `design` est écrit à
la main, comme avant : même JSON, même génération, mêmes mails ; avec un `design`, le `html` et le `text` saisis sont ignorés
(`W_MAIL_HTML_IGNORED`). Le passage de l'un à l'autre se fait dans l'interface (« Éditeur visuel » sur un mail écrit à la main
demande confirmation et se défait avec Ctrl+Z ; « Passer à l'écriture à la main » reprend le HTML et le texte dérivés).

Validation (sous `/services/N/templates/M/design/…`) : `E_MAIL_DESIGN_EMPTY` (aucun bloc), `E_MAIL_WIDTH`, `E_MAIL_COLOR`,
`E_MAIL_SIZE` (tailles, épaisseurs, arrondis), `E_MAIL_TEXT_SYNTAX`, `E_MAIL_VARIABLE_UNKNOWN` (variable qui n'est pas un champ
de l'événement), `E_MAIL_LINK` (un lien commence par `https://`, `http://`, `mailto:` ou une variable, sans espace),
`E_MAIL_COLUMNS` ; avertissements `W_MAIL_IMAGE_ALT`, `W_MAIL_BLOCK_EMPTY`, `W_MAIL_CONTRAST` (moins de 3:1), `W_MAIL_HTML_IGNORED`.
Les contrôles `E_MTA_TEMPLATE_*` (corps non vide, `$tpl$`, syntaxe Tera) portent sur le HTML et le texte dérivés.

L'éditeur (fenêtre « Éditeur visuel du mail ») travaille sur une copie : liste des blocs (ajouter, monter, descendre, supprimer),
propriétés du bloc choisi, réglages, sélecteur de variables, onglets Aperçu / HTML dérivé / Texte dérivé, problèmes ;
« Enregistrer » écrit en une modification annulable. **L'aperçu est dessiné par egui** (il n'y a pas de vue web) : il suit la
structure, les couleurs, l'alignement, la largeur et les tailles relatives, avec les variables affichées `‹nom›` ; il ne charge pas
les images (un cadre gris avec le texte alternatif), n'a pas de police serif et ne reproduit pas les particularités de Gmail ou
d'Outlook. Le bouton « Ouvrir dans le navigateur » écrit le HTML dérivé (variables remplacées par `[nom]`) dans un fichier et
l'ouvre : c'est le plus fidèle disponible sur le poste. Les images sont des adresses, pas des pièces jointes.

**Vérifié** : le rendu du HTML et du texte d'un mail d'exemple est affirmé en entier dans les tests ; le HTML dérivé est compilé et
rendu par Tera avec une valeur hostile (`<Ann> & co` ressort échappée) ; la validation (un test par code) ; un projet qui porte des
gabarits écrits à la main s'ouvre et génère les mêmes `seed.rs` ; l'éditeur s'ouvre et dessine sur le showcase (test egui). **Non
vérifié** : le rendu dans de vrais clients (Gmail, Outlook, Apple Mail), l'envoi d'un mail composé de bout en bout (le service
généré n'a pas été relancé avec lui : il reçoit les mêmes chaînes qu'avant dans `seed.rs`), l'aspect de l'aperçu à l'écran
(aucune capture n'a été regardée).

Ce code vient d'un service en production (`SERVICE_BUILDER_MTA.md`), débarrassé de tout ce qui le rattachait à un projet. Deux défauts y
ont été **corrigés** : (1) `dot_stuff` ajoutait un `\n` après le dernier segment, d'où un LF seul avant le point final des données
SMTP (RFC 5321 §2.3.8 exige des CRLF ; Postfix et d'autres refusent un LF seul depuis les attaques de « SMTP smuggling ») ;
(2) la clé DKIM n'était lue qu'en PKCS#1 (`BEGIN RSA PRIVATE KEY`), alors que `openssl genrsa` écrit du PKCS#8 (`BEGIN PRIVATE KEY`)
depuis OpenSSL 3 : le service démarrait puis échouait à **chaque envoi** ; les deux formats sont acceptés. Le nom d'affichage du
destinataire (`To`) vient des champs `firstname` et `name` de l'événement, ou `clientName`. Le code fixe est resté en français,
comme il a été écrit.

Vérifié sur le service généré, avec PostgreSQL : les 43 tests (SMTP contre un faux serveur, signature DKIM **vérifiée par un récepteur
indépendant** avec la clé publiée, rebonds sur une vraie session SMTP, déduplication, mise en file, semis des mails) ; et le binaire
lancé pour de bon : un message inséré dans la file est livré à un serveur SMTP, signé DKIM, rendu depuis le mail du projet (HTML
échappé), la ligne quitte la file, les métriques comptent la livraison. **Non vérifié** : une livraison vers un vrai MX sur Internet,
le STARTTLS contre un vrai serveur, le débit sous charge, la lecture de Kafka (les consommateurs sont ceux des autres services).

### Service temps réel (SSE)

Un service peut être **prêt à l'emploi** (`kind: "realtime"`, tuile « Service temps réel ») : il pousse vers les navigateurs, en
SSE, les événements que l'API publie sur un canal de **DragonflyDB** (ou Valkey, ou Redis : tout serveur qui parle le protocole).
Comme le service mail, c'est du **code fixe** (`crates/sb-codegen/templates/realtime`, repris tel quel) avec une entrée de données
de **cinq noms** (`RealtimeConfig`) : le canal (`live-events`), le chemin du flux (`/v1/events`), le cookie qui porte le jeton, l'émetteur
(`iss`) attendu, et le préfixe des clés de session (`sess`). Tout le reste (adresse de DragonflyDB, JWKS, limites) est dans
l'environnement, jamais dans le projet. Pas de base, pas de Kafka, pas de `eda-runtime`.

**Le contrat**, repris du `svc-realtime` de Clairtyx dont il est issu : le navigateur ouvre `GET <chemin>?client=<id de l'onglet>` avec
le cookie du jeton d'accès (EdDSA, clé publique lue sur `JWKS_URL`, claims `sub`, `sid`, `exp`, et facultativement `tid` et
`permissions`). L'API publie `{"type": "contact.updated", "tenantId", "permission": "contacts.view", "data": {"id"}}` : l'événement va
aux flux **de cette entreprise dont les droits contiennent la permission**, plus ceux des `accountIds` nommés, ou à tous les flux d'un
`accountId`. **Les entreprises sont facultatives** : une architecture sans multi-tenant omet `tid` dans les jetons et `tenantId` dans les
événements, et tout se passe dans une seule portée (« sans entreprise »). Les portées sont étanches : un flux avec entreprise ne reçoit
jamais un événement sans `tenantId`, ni l'inverse. Sans permissions non plus, on adresse des comptes (`accountId`, `accountIds`) ; un
événement sans destinataire explicite reste refusé. Un événement sans
destinataire explicite est refusé ; le type (`domaine.action`) devient la ligne `event:` et ne peut pas contenir de retour à la ligne ;
l'onglet auteur (`origin`) est exclu. `grants.updated` met à jour les droits d'un flux en cours de route, ou le ferme (membre retiré).
Un flux vit **tant que sa session vit** : l'API laisse `<préfixe>:<session>` = `{accountId, tenantId, exp}` à chaque jeton émis, et à
l'échéance du jeton le service relit cette trace au lieu de fermer. **Changement d'entreprise** : `sessionTrace` publie aussi, sur le
même canal, le message de contrôle `session.traced` (`{sessionId, accountId, tenantId}`), et les flux que la session a encore dans une
autre entreprise se ferment aussitôt ; `EventSource` rouvre 2 s après (`retry: 2000`) avec le nouveau jeton. Le flux est fermé et non
rattaché, car ses droits viennent du jeton. Un message pouvant se perdre, ou arriver juste avant qu'un flux s'ouvre avec l'ancien
jeton, la trace est aussi lue au premier passage du balayeur (15 s au plus) après l'ouverture et après un `resync` : seule une trace qui
nomme une autre entreprise, et pas plus ancienne que le jeton du flux, ou qui dit la session révoquée, ferme alors avant l'échéance.
**Session révoquée** : `sessionRevoke` remplace la trace par `{"revoked": true}`, pour la durée qu'il lui restait (`SET … XX KEEPTTL`),
et publie `session.untraced` (`{sessionId}`). Les flux de la session se ferment aussitôt et le service la retient 15 min : une
réouverture avec un jeton d'accès encore valable reçoit un `401`, après lequel `EventSource` ne réessaie pas. Le message ne porte que la
session et les flux ne sont pas indexés par session : le service parcourt ses flux à chaque révocation (55 µs mesurées avec 60 000 flux ouverts).

**Pourquoi il n'est pas une copie de `svc-realtime`.** Ce service-là envoie chaque événement à un `broadcast` que *chacun* des flux
ouverts lit pour décider s'il le concerne : le coût d'un événement est le nombre de flux ouverts. À 50 000 flux et 1 000 événements par
seconde, ce sont 50 millions de réveils et de tests par seconde, et un flux qui prend 256 messages de retard est fermé (son navigateur
rouvre, vérifie un jeton, relit son état : la charge s'ajoute à la charge). Chaque flux porte aussi ses 28 Kio. Mesuré, même banc :

| 50 000 flux ouverts, 1 000 événements/s, ~10 destinataires chacun | `svc-realtime` | service généré |
|---|---|---|
| Mémoire résidente | 1 446 Mio (29,5 Kio/flux) | **208 Mio (4,0 Kio/flux)** |
| CPU moyen | **13,6 cœurs** | **0,14 cœur** |
| Événements livrés | **70,0 %** (flux fermés parce qu'en retard) | **100 %** |
| Latence publication → arrivée (p50 / p99 / p99,9) | 24 ms / 161 ms / 253 ms | 0,5 ms / 1,0 ms / 3,1 ms |
| Ouverture des 50 000 flux | 4,8 s | 1,8 s |

Ce qui change, et pourquoi :

- **Un index de routage** (`registry.rs`) : les flux sont indexés par compte et par (entreprise, permission). Un événement est cherché
  puis remis à ses destinataires seulement : le coût suit le nombre de destinataires, pas le nombre de flux. Un test le vérifie (le
  temps d'un événement ne dépend pas du nombre de flux ouverts). La trame SSE est construite **une fois** et partagée (`Arc`) par les
  files qui la reçoivent.
- **Une file bornée par flux, jamais d'attente** : l'envoi ne bloque personne. Un flux qui ne lit pas (file pleine, ou impossible à
  écrire en 10 s) est fermé, les autres ne le sentent pas. La file est de 256 trames (`REALTIME_QUEUE`) : c'est un nombre de places,
  pas de la mémoire réservée. Elle doit absorber une rafale (un import en masse publie des centaines d'événements d'une entreprise
  d'un coup), et la boucle du relais cède la main tous les 64 messages pour que les écritures se vident ; un test a trouvé le cas.
- **Pas une tâche et un minuteur par flux** : un seul balayeur (`sweeper.rs`) visite 1/15 des flux chaque seconde, envoie le heartbeat
  (qui démasque une connexion morte) et regroupe les sessions à relire en `MGET` de 256 sur **une** connexion partagée (l'ancien code
  en ouvrait une par lecture). 50 000 flux qui se renouvellent toutes les 5 minutes sont 170 clés par seconde. Une session qu'on
  **ne peut pas vérifier** (Dragonfly injoignable) garde son flux 120 s (`REALTIME_RENEW_GRACE_SECS`) au lieu de fermer tout le monde.
- **Un événement `resync`, pas une fermeture générale.** Quand l'abonnement revient après une coupure, des événements ont pu être perdus
  (le pub/sub ne rejoue rien). L'ancien code fermait **tous** les flux d'un coup : 50 000 navigateurs rouvrent en même temps, chacun
  fait vérifier un jeton puis relit son état. Ici les flux reçoivent `event: resync` (étalé sur `REALTIME_RESYNC_SPREAD_SECS`, 10 s)
  et restent ouverts. **Le front doit traiter `resync` comme `grants.updated` : relire l'état qu'il affiche.**
- **Un petit serveur HTTP/1.1 dédié** (`http.rs`, parseur `httparse`) à la place d'axum/hyper. Première version, avec axum : 28,6 Kio par
  flux, dont 16 Kio de tampons que hyper alloue par connexion (8 Kio de lecture, 8 Kio d'en-tête de réponse : `INIT_BUFFER_SIZE`, aucun
  réglage ne les réduit) et la machine à états de la requête suivante, qu'un flux SSE n'a jamais. Un flux est ici une socket et une
  tâche qui attend la trame suivante. Une requête par connexion, toujours `Connection: close` : pas de keep-alive, pas de pipelining,
  donc pas de contrebande de requêtes, et un flux qui se termine emporte sa connexion (avec axum elle restait ouverte et inactive : un
  test l'a révélé). Requête de 8 Kio au plus lue en 10 s, une écriture qui dure plus de 10 s coupe le flux, un client qui envoie plus de
  1 Kio à un flux ouvert est coupé. Le TLS est l'affaire du proxy devant (Traefik, nginx).
- **Une mémoire bornée, donc pas d'OOMKill** : `REALTIME_MAX_CONNECTIONS` (60 000) refuse le flux suivant par un `503` avec un
  `Retry-After` qui varie un peu d'un refus à l'autre ; `REALTIME_MAX_PER_ACCOUNT` (20) ferme le plus ancien flux du compte plutôt
  que de refuser un navigateur qui se reconnecte avant que le serveur ait vu mourir l'ancienne connexion. Dimensionner le conteneur
  pour la limite : environ 15 Mio + 4 Kio × flux, plus les structures du noyau pour chaque socket (quelques Kio, hors RSS, comptées
  dans la limite d'un conteneur : estimation non mesurée, de l'ordre de 150 Mio pour 50 000). Le service relève lui-même la limite de
  descripteurs (`RLIMIT_NOFILE`) et l'écrit dans les journaux si elle reste trop basse.

Santé et métriques sont sur le même port : `/livez`, `/readyz` (503 tant que l'abonnement n'est pas actif), `/metrics` (Prometheus, jeton
`METRICS_TOKEN` ou `METRICS_ALLOW_OPEN=true` : flux ouverts, ouvertures, fermetures par raison, trames livrées, lots de sessions, `resync`).

Validation : un service temps réel n'a ni RPC, ni route, ni table, ni tâche, ni consommateur, ni mail (`E_RT_CONTENT`), un port HTTP
(`E_HTTP_PORT`) et ses réglages (`E_RT_CONFIG`) dont les noms ont un alphabet restreint (`E_RT_CHANNEL`, `E_RT_PREFIX`, `E_RT_COOKIE`,
`E_RT_ISSUER`, `E_RT_PATH`, qui refuse aussi `/livez`, `/readyz` et `/metrics`) ; ces réglages hors d'un service temps réel sont refusés
(`E_REALTIME_OUTSIDE`). `docker-compose.yml` ajoute DragonflyDB (port 6379).

**Vérifié**, sur le service généré et un vrai DragonflyDB (image officielle) : 48 tests unitaires (index, files, balayeur, jetons, parseur
HTTP) ; 8 tests sur de vraies sockets sans serveur de clés (réponse sans longueur, connexion fermée avec le flux, flux qui ne lit pas,
refus 401/503/405/404/400/431, CORS, préflight, santé et métriques) ; 5 tests contre DragonflyDB (événement publié → flux concernés
seulement, abonnement coupé → `resync` sans fermeture, session renouvelée ou révoquée, droits changés en cours de route) ; et l'outil de
charge `cargo run --release -p <service> --example load`, qui lance le binaire et mesure **ce processus** (RSS, CPU, latence). Sur une
machine de 16 threads, client et serveur sur la même machine (bouclage), un DragonflyDB dans Docker :

- 50 000 flux, 1 000 événements/s : le tableau ci-dessus ;
- **entreprises de 1 000 flux**, 500 événements/s, soit 500 000 trames/s : 15 005 000 trames livrées, 100 %, p99 9,4 ms, 3,7 cœurs (les
  écritures), 220 Mio ;
- **jetons de 20 s**, 60 s de test : 210 lots de sessions relus, aucun flux fermé, 0,14 cœur ;
- **redémarrage de DragonflyDB avec 50 000 flux ouverts** : abonnement perdu puis rétabli, aucun flux fermé, 49 993 `resync` comptés par
  les clients, mémoire et latence inchangées ; les événements publiés pendant la coupure sont perdus (le pub/sub ne rejoue rien), c'est
  ce que `resync` fait relire.

**Non vérifié** : un vrai navigateur (`EventSource`) ; Traefik ou nginx devant (en particulier le délai d'inactivité des réponses, que
le heartbeat de 15 s est censé tenir) ; la mémoire sous une vraie limite de conteneur (cgroup) ; plus de 50 000 flux ; une tenue de
plusieurs heures (fuites) ; DragonflyDB en cluster ; la reprise des événements perdus (les Streams `XADD`/`XREAD` avec `Last-Event-ID`
la permettraient, ce n'est pas fait) ; une entrée Kafka (seul le pub/sub est lu).

**Écrire dans le canal : l'étape `publishLive`.** Un flux n'écrit pas dans Redis à la main : l'étape `publishLive` (« Pousser vers les
navigateurs », proposée dès que le projet a un service temps réel) nomme le **service temps réel** (le canal vient de ses réglages, il
n'est donc écrit nulle part ailleurs), le type de l'événement (`domaine.action`), les destinataires et au plus 4 données. Le message
JSON publié est exactement celui que lit le service (`{"type", "accountId" | "tenantId" + "permission" + "accountIds", "origin", "data"}`).
Les destinataires sont obligatoires, comme côté service : un compte (`accountId`, seul), ou une permission (`module.view` /
`module.manage`) et/ou des comptes, dans une entreprise (`tenantId`) ou, sans elle, parmi les flux sans entreprise.

**Les droits d'un compte ont changé : l'étape `liveGrants`.** `grants.updated` est un message de contrôle que `publishLive` refuse
d'émettre. L'étape `liveGrants` (« Droits modifiés ») le publie : `accountId`, `tenantId` (facultatif) et `permissions` (liste de
`module.view|manage`). Avec `permissions`, les flux ouverts de ce compte dans cette entreprise adoptent les nouveaux droits et le
navigateur relit son état ; sans, ils se ferment (le compte a quitté l'entreprise). Même tampon, même envoi après le commit.

**La trace de session : `sessionTrace` et `sessionRevoke`.** Le service temps réel ne garde un flux ouvert que tant que `<préfixe>:<session>` = `{accountId, tenantId, exp}` existe dans le serveur clé-valeur. L'étape `sessionTrace` (session, compte, société facultative, durée en secondes = celle du jeton d'accès) l'écrit avec cette durée de vie ; `sessionRevoke` la marque révoquée (déconnexion, jeton de renouvellement révoqué : les flux se ferment tout de suite). Le préfixe vient des réglages du service temps réel (`sessionKeyPrefix`) : les deux côtés ne peuvent pas diverger. Comme `publishLive`, c'est écrit après le commit, au mieux (un échec est journalisé).

- **Après le commit, jamais avant.** Le flux garde l'événement dans un tampon (`eda_runtime::live::Live`) et le publie juste après
  `tx.commit()`, y compris pour le commit d'une étape `respond` : un flux qui échoue n'envoie rien, et un navigateur n'apprend jamais un
  changement que la base n'a pas. Le tampon n'existe que dans les flux d'un service qui a une telle étape. Dans une étape *Code Rust*
  qui fait un `return` anticipé, il faut écrire `live.flush().await;` après `tx.commit().await?;`.
- **Au mieux.** Le pub/sub ne garde rien et la base est la vérité : un événement qui ne part pas est journalisé (`live events not
  published`) mais ne fait pas échouer la requête. Le navigateur relit son état à chaque événement et sur `resync`. Ce n'est pas une
  garantie de livraison ; pour celle-là il faut l'étape `publish` (outbox, Kafka). Le tampon est envoyé en un seul aller-retour (pipeline).
- **Le serveur** est `DRAGONFLY_URL` (obligatoire si `APP_ENV=production`, `redis://localhost:6379` sinon), vérifié au démarrage
  (`eda_runtime::live::check_config`) ; la connexion est faite au premier événement puis gardée. Le client Redis n'est compilé que par
  les services qui ont l'étape (feature `live` du runtime).
- **Validation** (les règles du service, vues avant l'exécution) : `E_LIVE_SERVICE` (inconnu ou pas temps réel), `E_LIVE_EVENT` (format,
  64 caractères, et les noms réservés `grants.updated`, `session.traced`, `session.untraced` et `resync`), `E_LIVE_PERMISSION`, `E_LIVE_AUDIENCE` (aucun destinataire, ou un
  compte mêlé à une permission, une entreprise ou une liste), `E_LIVE_DATA` (plus de 4 entrées, clé non alphanumérique ou en double), et
  les types des expressions (UUID pour les comptes, l'entreprise et l'onglet d'origine).

### Persistance et outbox

Chaque service possède **sa propre base PostgreSQL** (`<SERVICE>_DATABASE_URL`, créée au démarrage si elle
n'existe pas). Un flow s'exécute dans **une transaction** (`tx`) : ce qu'il écrit et les événements qu'il publie
sont validés ensemble, ou pas du tout. Elle s'ouvre **au premier bloc qui en a besoin**, sur chaque chemin : les gardes du
début (vérifier un jeton, `rateLimit`, `requirePermission`, un refus, un hachage, `cacheGet`, un `httpCall`, les objets S3) passent
sans prendre de connexion au pool, si bien qu'une rafale de requêtes refusées en 401 ou 429 ne l'épuise pas. Une branche dont un
bras répond toujours peut l'ouvrir dans ce bras seulement (`GET /me` : le succès du cache répond sans transaction, le manque
l'ouvre pour son `select`) ; une boucle qui en a besoin l'ouvre avant elle. Un chemin qui n'en a jamais besoin n'en ouvre pas, et
n'a rien à valider. Un bloc qui contient du Rust brut (`code`, expression ou condition `raw`) est supposé s'en servir. Un flow ne parle donc jamais à Kafka : l'étape *Publier* écrit une ligne
dans la table `outbox`, et un **relais** la transmet au broker.

**Une étape lente ne tient pas de connexion tant que rien n'est écrit.** `hashPassword`, `verifyPassword`, `passwordStrength`,
`callRpc`, `httpCall` et les objets S3 attendent leur tour, un calcul ou un autre service, sans la base. Si la transaction n'a
fait que lire (`only_reads`), elle est close avant l'étape et sa connexion rendue ; le premier bloc suivant qui a besoin de la
base en ouvre une autre, avec sa place s'il écrit (`pause_tx`, `resume_tx`). Rien n'est perdu : en `READ COMMITTED` et sans
verrou, chaque instruction voyait déjà ce qui est validé quand elle s'exécute. Ce qui a été lu peut donc avoir changé quand on
écrit, **comme avant** : quand cela compte (un jeton à usage unique, un solde), la condition est dans le `where` de l'écriture.
Dès qu'un bloc a **écrit, verrouillé (`lock`) ou exécuté du Rust brut**, la transaction reste ouverte jusqu'au bout :
l'écriture, l'outbox et l'`audit` sont validés ensemble. Une étape lente placée là garde sa connexion et ses verrous, et
`sb validate` le signale (`W_SLOW_STEP_AFTER_WRITE`, `W_HTTP_CALL_AFTER_WRITE`) : la mettre avant la première écriture. Le refus
d'un `verifyPassword` qui publie (`onFail`) et un `fail` avec `publish` ouvrent leur transaction pour leur événement. Un consumer `idempotentOn` écrit sa marque
d'abord : il garde sa transaction. Les règles sont dans `sb_model::transaction`, partagées par le générateur et la validation.
Mesuré sur un service de connexion (4 hachages à la fois, 10 connexions), 200 connexions simultanées vers des adresses au
hasard : le p99 d'un renouvellement de session (connexion TCP établie) passe de 1 386 ms à 11 et 34 ms sur deux essais, et les
connexions en transaction de 7,5 à 1 en moyenne.

**Part du pool réservée aux lectures.** Quand le disque gèle, chaque `COMMIT` qui a écrit attend, sa connexion prise : sans
précaution tout le pool y passe, et un `select` qui n'a rien à écrire attend aussi son `BEGIN`. Le pool reste unique
(`DATABASE_MAX_CONNECTIONS`, 10), mais un flow qui écrit prend d'abord une **place** (`eda_runtime::write_place()`, avant la
connexion, rendue après le commit), et il y a moins de places que de connexions : la différence,
`DATABASE_READ_RESERVED_CONNECTIONS` (un quart du pool par défaut, donc 0 sous 4 connexions ; 0 : pas de réserve), reste aux
lectures, qui peuvent aussi utiliser tout le reste. Un second pool figerait le partage : les lectures y perdraient les connexions
que les écritures n'utilisent pas. Lit seulement un flow dont **aucun** bloc, sur aucun chemin, n'écrit en SQL, ne verrouille
(`lock`), ne publie, ni ne contient du Rust brut (`only_reads`, `service.rs` : un bloc qui n'y est pas nommé écrit) ; les écritures
du cache, les événements des navigateurs et `callRpc` n'écrivent pas dans cette base. Le relais et la purge des doublons prennent
une place eux aussi.

Un flow qui n'écrit que sur **certains** chemins (un `GET` qui recopie une donnée absente) commence comme une lecture, et ne prend sa
place qu'au premier bloc qui écrit (`late_place`, `take_place`). Il ne la demande jamais en tenant sa connexion : les écritures qui
ont une place et attendent une connexion, et lui qui aurait l'inverse, se bloqueraient. Il clôt donc sa transaction, qui n'a fait que
lire sans verrou, prend la place, puis en ouvre une autre ; en `READ COMMITTED` chaque instruction voit de toute façon ce qui est
validé quand elle s'exécute. Ce qu'il écrit reste dans une seule transaction. Un flow dont tous les chemins qui aboutissent écrivent
(un refus ne compte pas) prend sa place d'emblée, sans cet aller-retour ; une boucle qui écrit la prend avant son premier tour. L'attente d'une place compte dans `<handler>__tx_begin` et abandonne comme celle du pool (5 s).

```mermaid
flowchart LR
  F["flow<br/>(transaction tx)"] -- "INSERT" --> O[("outbox")]
  O -- "lignes dues" --> R["relais"]
  F -. "réveil après le commit" .-> R
  R -- "publie" --> K(("topic"))
  R -. "après X échecs" .-> D(("topic.dlq"))
```

- **Réveil** : après son commit, le flow réveille le relais **de son propre processus** (`outbox::wake()`, en mémoire) :
  l'événement part aussitôt. Un commit écrit à la main sans cet appel est vu quelques dizaines de millisecondes après
  (`enqueue` dit au relais de regarder à 25 ms, puis de moins en moins souvent). Un minuteur (1 s) couvre les reprises et
  les événements d'un réplica arrêté. **Jamais de `NOTIFY` dans la transaction** : PostgreSQL garde un verrou unique de la
  notification à la fin du `COMMIT`, et tous les commits qui publient passent alors un par un (10 fois moins de débit).
- **Reprises** : backoff exponentiel (1 s, 2 s, 4 s… jusqu'à 60 s). Après `maxAttempts` échecs (réglage du projet,
  surchargeable par `OUTBOX_MAX_ATTEMPTS`), l'événement est écrit sur `<topic>.dlq` avec les en-têtes `x-origin`,
  `x-attempts` et `x-error`, et la ligne reste dans la table avec `dead_at` renseigné. Si la DLQ est elle-même
  injoignable, la ligne reste en attente : rien n'est perdu en silence.
- **Débit** : un lot de 50 lignes part clé par clé en parallèle ; dans une clé, chaque événement attend l'accusé du
  précédent (sur un poste de développement : environ 3 000 événements/s sur 40 clés, 200/s sur une seule).
- **Ordre** : les événements d'une même clé restent dans l'ordre, un événement en attente de reprise retient les
  suivants de sa clé (jusqu'à ce qu'il parte en DLQ). Un seul relais travaille à la fois entre les réplicas
  (verrou consultatif) ; celui qui trouve la place prise réessaie 50 ms plus tard.
- **Garanties** : at-least-once. Un crash entre l'accusé de Kafka et le commit republie la ligne ; les consumers
  doivent être idempotents. Les lignes publiées sont supprimées.
- **Étape Code Rust** : `tx` est disponible pour écrire ses propres données. Un `return` anticipé doit appeler
  `tx.commit().await?` avant, sinon tout est annulé (événements compris), puis `eda_runtime::outbox::wake()` s'il a publié.

Ce qui n'est pas modélisé s'écrit à la main dans une étape *Code Rust* : un `HAVING` ou une jointure d'une table à elle-même, un corps JSON imbriqué pour un appel à une API externe.

### Pourquoi générer plutôt qu'interpréter ?

Le résultat est du **Rust ordinaire** : lisible, versionnable, débogable, sans runtime propriétaire ni verrou
fournisseur. L'inconvénient assumé : le code exporté est un artefact. L'export écrase les fichiers, la logique
sur mesure vit dans les étapes *Code Rust* du projet.

L'export retire aussi ce qu'il ne produit plus (`remove_stale`, `sb-app/src/lib.rs`) : une route, un consumer ou un service
supprimé, un module devenu dossier (`b.rs` à côté de `b/mod.rs` ne compile pas, E0761). Après l'écriture, il parcourt
`contracts/`, `runtime/` et `services/` (sans les `target` de cargo, sans suivre les liens) et supprime les fichiers absents de
la génération dont le commentaire de tête porte `@generated by service-builder`, puis les dossiers devenus vides ; `sb generate`
les liste. Un fichier sans cet en-tête reste : ceux de l'utilisateur, mais aussi `openapi.json` et une partie des services prêts
à l'emploi (mail, temps réel), à effacer à la main quand le service disparaît. Les fichiers de `sb infra` ne sont pas concernés.

### Les compromis qu'on a dû faire

- **`rdkafka` avec la feature `curl`.** librdkafka 2.12 inclut `<curl/curl.h>` même quand curl est désactivé
  (`#define WITH_OAUTHBEARER_OIDC 0` testé avec `#ifdef`). Sans cette feature, la compilation échoue sur toute machine
  sans `libcurl-dev`. Le workspace généré l'active (et le documente) ; à retirer quand l'amont sera corrigé.
- **Formatage.** Le générateur écrit lui-même un Rust commenté et valide (vérifié avec `syn`), puis `sb-app` passe
  `rustfmt` en parallèle si disponible. On n'utilise pas `prettyplease` : il supprime les commentaires.
- **DLQ.** Un message empoisonné est mis de côté, et si l'écriture sur la DLQ échoue elle est retentée sans fin
  (cela bloque la partition) : on ne perd jamais un message en silence.

## L'application

La fenêtre est en egui (`crates/sb-egui`, dossier `pages/`), en mode immédiat : chaque image, chaque page est
redessinée à partir de l'état (`fn page(app, ui)`), sans widgets à garder ni signaux à brancher. Tout ce qui est
« intelligent » reste dans `sb-app` et se teste sans fenêtre.

- **Canvas** (`canvas.rs`, graphe pur dans `graph.rs`) : le graphe est *calculé* à partir du projet (producteurs et
  étapes `Publish` pour les flèches orange, consommateurs pour les vertes, étapes `CallRpc` pour les appels). Les
  positions sont stockées dans le projet et écrites au lâcher du nœud (une modification dans l'historique). Une
  flèche tracée depuis la poignée de sortie d'un nœud édite le projet (`graph::connect`) : producteur, consommateur ou mail.
  - **Tracé** (`route.rs`, pur) : chaque flèche est une suite de segments horizontaux et verticaux, la moins coûteuse
    d'un ensemble fini de chemins (longueur, virages, et surtout nœuds traversés). Les segments superposés de flèches
    différentes sont ensuite écartés en voies ; celles qui ont le même départ ou la même arrivée gardent un tronc commun.
  - **Mise en évidence** (`Graph::focus`) : la sélection garde vifs ses appels et son temps réel (dans les deux sens), les
    topics qu'elle publie jusqu'à leurs consommateurs, et ceux qu'elle consomme jusqu'à leurs producteurs ; le reste
    s'estompe.
  - **Domaines** (`Project::domains`, `domains.rs`) : `{ name, services, topics }`, dessinés en cadres, sans effet sur le code
    généré. Un service peut être dans plusieurs domaines (*Accounts* entre *Auth* et *Workspace*) ; un topic qu'aucun
    domaine ne nomme suit ses producteurs, ou à défaut ses consommateurs. `arrange` range le canvas : les éléments d'un
    domaine ensemble, ceux de deux domaines entre les deux. Un membre inconnu, un nom vide ou en double n'est qu'un
    avertissement (`W_DOMAIN_MEMBER`, `W_DOMAIN_NAME`, `W_DUPLICATE_DOMAIN`).
- **État et historique** (`app.rs`) : les pages lisent un instantané `app.project()` (un `Rc<Project>`, valable pendant
  qu'on modifie), et toute modification passe par `app.edit(|p| …)`, qui garde l'historique
  (annuler/rétablir par les boutons de la barre ou Ctrl+Z / Ctrl+Maj+Z / Ctrl+Y, 100 niveaux), fige les numéros de champs et marque le projet comme modifié. Fermer ou ouvrir avec des
  modifications demande quoi en faire. Le fichier est rechargé quand un autre programme (un agent avec `sb`) le modifie,
  sauf si des modifications locales sont en cours.
- **Formulaires** (`form.rs`, `steps.rs`) : un formulaire modal générique. Ceux des étapes sont dérivés du JSON Schema du
  modèle (`sb_app::stepform`) : les ~35 types d'étapes sont couverts sans code propre, et un nouveau champ du modèle
  apparaît seul. Un test fait faire l'aller-retour formulaire → étape à toutes les étapes des exemples.
- **Renommages** (`sb_app::rename`) : message, topic, service, RPC et table se renomment avec toutes leurs références
  (les étapes sont parcourues en JSON, en ne touchant que les champs qui portent vraiment ce genre de nom). Un test
  vérifie, sur les deux exemples, qu'un renommage ne crée aucune erreur de validation.
- **Saisie** : un champ texte n'édite le projet qu'à la validation (Entrée ou perte du focus ; Échap annule) : une
  entrée d'historique par changement, pas une analyse par touche (`widgets::text_field`, `pages/common.rs`).
- **Boucle d'analyse** : après chaque modification, `analyze(project)` tourne sur un fil à part, dont le résultat revient
  par un canal lu à chaque image. Les réponses arrivées dans le désordre sont ignorées (compteur de génération).
- **Thème** : `theme.rs` reprend les couleurs de l'ancienne interface web (fond bleu nuit, accent orange) ; `fonts.rs`
  charge Inter (quatre graisses, chacune une famille egui) depuis le système ; `icons.rs` dessine les icônes SVG de la
  version web. `cargo test -p service-builder --test screens -- --ignored` peint la fenêtre sans écran (wgpu, Vulkan
  logiciel suffit) et écrit une capture PNG par page : c'est ainsi que le rendu se vérifie. Le test `smoke` dessine
  toutes les pages des deux exemples avec chaque sélection.

### CLI pour les agents

Un agent pilote Service Builder par la CLI `sb`, pas par un serveur MCP : rien à configurer chez le client, pas de
schémas d'outils chargés en permanence dans son contexte, et une seule interface à maintenir (celle de la CI).
`sb-app::cli` porte les commandes (`COMMANDS` : nom, arguments, description, d'où sortent `sb help` et l'onglet
**Agents**) ; `execute` rend ce qu'une commande répond (`Done` : stdout, stderr, code), ce qui la rend testable sans
processus. Le binaire `sb` et l'application (`service-builder describe`, traité dans `main.rs` avant d'ouvrir une
fenêtre quand le premier argument est une commande) appellent le même `cli::run` : l'AppImage seule suffit.
Code de sortie : 0, 1 si le projet a des erreurs (`validate`), 2 si la commande a échoué.

`sb-app::agent` est la logique sans fenêtre. Les commandes travaillent sur le *fichier* : chacune le relit, chaque
édition le réécrit. Le fichier est celui de `-p` (ou `SB_PROJECT`), sinon le dernier projet chargé (`sb use`, ou celui
ouvert dans l'application). `sb patch` applique add / replace / remove / move / copy (RFC 6902) sur le JSON, vérifie
que le résultat est un projet, puis seulement l'enregistre, donc un échec à mi-chemin ne laisse rien. Une opération
tient en une ligne (`sb patch replace <chemin> <valeur>`, la valeur étant du JSON, `@fichier`, `-` ou un texte), ou
plusieurs viennent d'un fichier, de stdin ou d'un tableau JSON en argument. Après une édition, la réponse ne détaille
que les diagnostics *nouveaux* et *résolus* (deux diagnostics sont les mêmes si code et message le sont : le chemin
bouge quand on insère un élément avant), plus le total ; `sb validate` liste tout. Les opérations d'un même appel sont
validées une seule fois : c'est le mode « lot ». Les chemins acceptent des sélecteurs `clé=valeur` dans les tableaux
(`/services/name=Orders/rpcs/name=CreateOrder/steps/id=h2`), plus stables que des index qui glissent à chaque
insertion ; `insert_before` et `insert_after` posent une valeur à côté d'un élément repéré ainsi. `sb get <chemin>`
lit une partie du projet avec les mêmes chemins, pour ne pas payer le fichier entier. `sb describe` liste, une ligne
par élément, les schémas, les topics et, pour chaque service, les ids et types d'étapes de ses RPC, routes, consumers
(avec leur champ de dédoublonnage) et tâches planifiées, ainsi que ses tables avec leur clé primaire, leurs
contraintes `UNIQUE`, index et clés étrangères. `sb sample showcase` renvoie un projet **valide** qui montre chaque
type d'étape et les fonctions qui les entourent (`sample::showcase`) : un test échoue si un type d'étape n'y figure
pas, pour qu'un agent le voie toujours utilisé. Un sélecteur sans résultat dit ce qui existe, un sélecteur ambigu est
refusé. `sb schema` sert le JSON Schema du projet, **dérivé des types** (`schemars`, les commentaires de doc
deviennent des descriptions) : il ne peut pas diverger du modèle, et un test valide le projet d'exemple contre ce
schéma. Sans argument il liste les définitions ; `sb schema Step` renvoie celle-ci et ce qu'elle référence.

**Le kit** (`sb-app::kit`, `crates/sb-app/kit/`). `sb kit` fournit les markdowns qui apprennent ces commandes à un
agent, embarqués dans le binaire (`include_str!`) donc toujours à la version des commandes : des agents
(`service-builder-architect`, `service-builder-reviewer`), des skills (`service-builder-cli`, `-patching`,
`-modeling`), une règle et des commandes slash (`/sb-edit`, `/sb-review`, `/sb-export`). `sb kit install [dossier]`
les écrit dans `<dossier>/.claude/` (écrit, mis à jour ou inchangé) ; `sb kit show <genre>[/<nom>]` les imprime pour
les autres outils. Un test refuse un markdown qui cite une commande `sb` qui n'existe pas.

Pour que les éditions d'un agent apparaissent, l'UI compare la date de modification du fichier à celle qu'elle a lue
ou écrite en dernier quand la fenêtre reprend le focus.

#### Rapports des agents

`sb-app::feedback` tient, par projet, un fichier d'état dans `.service-builder/` (compteur de commandes, case d'activation,
rapports en attente ; `<projet>.feedback.json`, l'ancien `<projet>.mcp.json` étant relu une fois). Les commandes de
lecture et d'édition d'un agent (`describe`, `get`, `patch`, `set`, `files`, `cat`) appellent `tick` ; toutes les
`REPORT_EVERY` commandes, la demande de rapport part sur stderr à côté de la réponse, et le compteur repart de zéro (un
fichier d'état illisible ne gêne jamais la commande : on ne le réécrit pas). `sb report` valide (1 à 5 suggestions,
longueurs bornées, 20 rapports en
attente au plus) et range le rapport. Pas de jeton GitHub ni d'envoi automatique, pour deux raisons : un rapport écrit
par un agent peut contenir, malgré la consigne, un détail du projet, et une issue est publique. L'app construit donc
une URL « new issue » pré-remplie (corps tronqué pour tenir dans la limite d'URL de GitHub) et l'ouvre dans le
navigateur (`egui::OpenUrl`), limité aux pages du dépôt.

### Infra : les fichiers qui lancent les services

Service Builder ne démarre plus rien lui-même (plus de moteur de conteneurs, de `up`/`down`, de logs) : l'onglet **Infra**
(`pages/infra.rs`) règle l'infrastructure et le bouton **Exporter l'infra** (aussi dans le menu ⋮ de la barre d'outils, `files::export_infra`)
écrit tous les fichiers qui la lancent dans un dossier, le même que celui du code exporté (l'image se construit depuis
lui). `docker compose up -d` fait le reste. Trois couches :

- **Le réglage** (`sb-model/src/pods.rs`, clé `pods` du projet, absente tant qu'elle vaut les défauts) : les ressources
  (`cpuset`, politique de redémarrage, mémoire d'un service, de Kafka, de PostgreSQL ; le swap est plafonné à la même
  valeur), la publication des ports sur `127.0.0.1`, un fichier d'environnement (les secrets restent hors du projet ; voir
  « Les variables » plus bas), Adminer et Kafka UI, Garage (`garage`, actif par défaut, sans effet
  tant qu'aucun service n'a d'étape objet), et **Traefik** : domaine, e-mail ACME, ports, tableau de bord,
  interfaces ouvertes et leur protection, limite de débit, un sous-domaine par hôte, et les **frontends** (nom, sous-domaine,
  port du serveur de développement sur l'hôte, ou `upstream`, l'adresse du service de la pile qui sert le build). Validé comme le reste
  (`E_PODS_*`, pointeurs `/pods/...`, affichés sous le champ fautif) : tout ce qui finit dans un YAML y est vérifié.
- **Les fichiers** (`sb-codegen/src/pods.rs`, purs et testés) :
  - `docker-compose.yml` : l'infrastructure (Kafka, PostgreSQL, Mailpit, DragonflyDB) avec ses ports sur `127.0.0.1` (aucun
    mot de passe ne les protège), le **même** fichier que « Exporter le code » écrit (`workspace::docker_compose`) ;
  - `docker-compose.override.yml` : ce que `docker compose` fusionne par-dessus, sans `-f` : limites de ressources,
    Adminer, Kafka UI, Garage, Traefik et les services eux-mêmes. Kafka y reçoit un second écouteur, `EXTERNAL` sur
    `localhost:9092`, pour que le port publié par le fichier de base reste celui où `cargo run` le trouve ; l'override ne
    republie aucun port du fichier de base (fusionnés, ils seraient liés deux fois) ;
  - `Dockerfile` (deux images : `builder`, Rust + cmake, et `runtime`, Debian + OpenSSL), `build.sh`, `.dockerignore` ;
  - si Traefik est actif, `traefik/traefik.yml` et `traefik/dynamic/{services,routers,middlewares}.yaml` ; avec Garage,
    `garage/garage.toml` et `garage/init.sh`.
  L'onglet les montre à droite, tels qu'ils seront écrits. L'en-tête de l'override rappelle les commandes, dans l'ordre :
  construire les deux images, compiler les services dans le conteneur `builder` (sources montées en lecture seule, trois
  volumes pour le registre de cargo, le dossier de build et les binaires ; rien de BuildKit, Docker classique suffit),
  `docker compose up -d`, puis `sh garage/init.sh`.
- **L'écriture** (`sb-app/src/infra.rs`, `export_infra`, aussi `sb infra <projet> <dossier>`) : refuse un projet qui a des
  erreurs, n'écrit pas un fichier dont le contenu n'a pas changé, et tire une fois pour toutes les secrets de Garage.
  Il note dans `.sb-infra.json` l'empreinte de ce qu'il a généré : un fichier modifié à la main (ou sans trace) est
  conservé, la nouvelle version va dans `<fichier>.sb-new` et l'export le signale ; `sb infra … --overwrite` le
  remplace après l'avoir copié dans `<fichier>.sb-old`.

**La stack.** Kafka (KRaft, joint en `kafka:19092` par les conteneurs), PostgreSQL (une base par service, volume
`postgres-data`), Mailpit s'il y a un service mail, DragonflyDB s'il y a un service temps réel, un `rateLimit` partagé ou une étape de cache, Garage s'il y a une étape
objet, puis les services : `KAFKA_BROKERS`, `<SERVICE>_DATABASE_URL`, `<SERVICE>_URL` des autres services, `DRAGONFLY_URL`,
`SMTP_HOST`, `JWKS_URL` sont posés pour qu'ils se trouvent par leur nom. Les services s'arrêtent sur `SIGINT`, relayé par un
processus init (sans lui, le premier processus d'un conteneur ignore le signal et l'arrêt attend dix secondes).

**Les journaux.** Docker les garde sans limite par défaut, jusqu'à remplir le disque. L'ancre `x-limits` pose donc `logging`
(`json-file`) pour tous les conteneurs de l'override : `pods.logMaxSize` (`10m`) et `pods.logMaxFiles` (3), et Traefik a les siens,
`traefik.logMaxSize` (`50m`) et `traefik.logMaxFiles` (5). L'unité est obligatoire (`E_PODS_LOGS`). Un conteneur déjà créé ne
change qu'une fois recréé (`docker compose up -d` le fait), et perd alors son ancien journal. Un service déclaré dans un fichier
compose à soi n'a pas cette ancre : il pose son propre `logging`.

**Les variables.** Chaque service ne reçoit que ce qu'il lit (`sb-codegen/src/envs.rs`) : ce que lit le code de son genre et des
fonctions du runtime qu'il emploie (des listes qu'un test compare au code généré), les noms que donnent ses étapes (`keyEnv`,
`secretEnv`, `baseUrlEnv`…) et ceux que lit le Rust du projet (`std::env::var("NOM")`, ou un nom entre guillemets qui est aussi
dans le fichier). Le compose les nomme sans valeur (`JWT_SIGNING_KEY:`) et `docker compose` les prend dans le fichier
d'environnement : un `.env` à côté du compose est lu tout seul, un autre se donne par `--env-file` ou
`COMPOSE_ENV_FILES` (l'en-tête et `sb infra` donnent la commande). Sans lui les services repartiraient sans leurs clés : une ligne
`x-env-file` exige une de ses variables, et compose refuse alors de démarrer. Un fichier de l'hôte qu'une variable
désigne par un chemin absolu (`DKIM_PRIVATE_KEY_PATH`) est monté en lecture seule dans les services qui la lisent. `sb infra` nomme
les variables du fichier que personne ne lit.

**Les interfaces d'administration.** Le tableau de bord de Traefik, Adminer, Kafka UI et Mailpit n'ont **aucun routeur
public** par défaut : chacun a un port sur `127.0.0.1`. `traefik.publicAdmin` les ouvre une par une (`dashboard`, `adminer`,
`kafkaUi`, `mailpit`), chacune sur son hôte, et exige une protection (`E_PODS_ADMIN_OPEN`) : `adminAuthEnv`, la variable qui
contient une ligne `utilisateur:hash` de `htpasswd -nB` (entre apostrophes dans un `.env`, le hash a des `$`), lue par Traefik
quand il charge sa configuration ; ou `adminAllow`, des adresses. Avec les deux, il faut les deux. `172.16.0.0/12` et tout réseau
qui le recoupe sont refusés (`E_PODS_ADMIN_ALLOW`) : un visiteur en IPv6 peut arriver avec l'adresse de la passerelle Docker.
Docker peut aussi prendre des réseaux dans `192.168.0.0/16` quand les premiers sont épuisés : n'y admettre que le sien.
`adminAuth` (le hash dans le projet) reste accepté ; seul, il n'ouvre plus rien (`W_PODS_ADMIN_CLOSED`).

**Traefik.** Sans domaine : HTTP sur `*.localhost` (résolu par les navigateurs), sans certificat. Avec un domaine :
redirection vers HTTPS et certificats Let's Encrypt (défi HTTP : le port 80 doit être joignable). Pas de fournisseur
Docker, donc pas d'accès au socket du moteur : les routes sont des fichiers. Chaque frontend a son
hôte ; l'API est sur le sien (`api.`). Les chemins viennent des routes du projet : un service seul sous un premier
segment reçoit tout le segment (`/orders`), des services qui en partagent un (`/auth/login` ici, `/auth/me` là) gardent
chacun leurs chemins, et le plus profond l'emporte (priorité). Un service est servi une seule fois, tel quel, sauf
s'il **lit** quel frontend l'appelle (un champ d'une requête de route avec `source` = l'en-tête `X-Frontend-ID`) :
lui seul est alors servi une fois par frontend sous `/<nom du frontend>`, que Traefik retire en posant `X-Frontend-ID`
= le nom du frontend, par-dessus ce qu'a envoyé le client. Avec des frontends, Traefik
répond au CORS (origines des frontends, avec identifiants) et les services démarrent avec `CORS_ORIGINS` vide pour que
l'en-tête ne parte pas deux fois. Le proxy expose `Retry-After`, comme les services. Les chemins `/.well-known/...` sont
servis sans préfixe.

`rateAverage` et `rateBurst` limitent toute l'API. `traefik.rateLimits` ajoute une limite plus basse à un service
(`{ "service": "Auth", "average": 20, "burst": 100 }`), comptée par adresse, un `/64` entier en IPv6 ; ses chemins
`/.well-known/...` n'ont que la limite de l'API. Les limites passent après le CORS : le navigateur lit le 429, et une requête
préalable n'est pas comptée.

Un frontend est soit un serveur de développement sur l'hôte (`port`, joint en `host.docker.internal`), soit un service de la
pile qui sert son build : `"upstream": "http://frontend:8080"`, écrit tel quel dans `services.yaml` (`port` est alors inutile).
Ce service n'est pas généré : il se déclare dans un fichier compose à soi, sur le réseau du projet. Le conteneur de Traefik ne
connaît l'hôte (`extra_hosts`) que si un frontend s'y trouve. `localhost` est refusé (`E_PODS_FRONTEND_UPSTREAM`) : ce serait le
conteneur de Traefik. Avec un domaine, un frontend servi depuis l'hôte est signalé (`W_PODS_FRONTEND_DEV`) : un serveur de
développement donne ses sources, et des fichiers de la machine, à qui les demande.

**Garage (stockage objet des services générés).** Dès qu'un service a une étape objet (`objectPut`, `objectGet`, `objectDelete`,
`objectPresignGet`, `objectPresignPut`) et que `pods.garage` est actif, la stack contient un Garage à un seul nœud
(`dxflrs/garage:v2.0.0`, volumes `garage-meta` et `garage-data`). Les services concernés, et eux seuls, reçoivent
`S3_ENDPOINT=http://garage:3900`, `AWS_REGION=garage`, et le nom du bucket dans chaque variable que leurs étapes
nomment : un bucket par variable, nommé d'après elle (`AVATAR_BUCKET` donne `avatar-bucket`). (Ce Garage n'a rien à voir
avec celui où Service Builder range ses projets, voir « Stockage des projets ».)
- **Les secrets ne sont pas générés** : le secret du nœud (`garage/rpc.env`) et la clé d'accès des services
  (`garage/s3.env` : `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`) sont tirés au hasard une fois par `export_infra`,
  écrits en `0600` dans le dossier d'export, et jamais réécrits. Ils ne sont ni dans le projet ni dans la liste de
  fichiers. Les `AWS_*` du fichier d'environnement du projet ne sont pas donnés à ces services : dans la stack, c'est la
  clé de ce Garage qui compte.
- **`garage/init.sh`**, à lancer après `docker compose up -d` (et relançable : chaque étape regarde avant d'agir), passe
  par la ligne de commande de Garage dans son conteneur : layout du nœud, import de la clé, création des buckets, droits de
  lecture et d'écriture. Les services n'attendent pas Garage : rien n'est demandé au stockage à leur démarrage.
- **Les URL signées** portent l'hôte : `S3_PUBLIC_ENDPOINT` est l'adresse que le navigateur atteint. Avec Traefik,
  l'hôte `s3.` (réglable) mène à Garage, sans authentification (la signature en est une, et `Authorization` appartient
  à S3) et avec le CORS des frontends, nécessaire à un `PUT` signé depuis une page. Sans Traefik, le port S3 est publié
  sur `127.0.0.1` (le premier libre après ceux des interfaces) si les ports sont publiés ; sinon la variable n'est pas
  posée et les URL signées gardent l'adresse interne.
- `pods.garage` à `false` : ni conteneur ni variables, le stockage est celui que désigne le fichier d'environnement.

Vérifié : `docker compose config` sur l'export de l'exemple complet avec Traefik (fusion des deux fichiers valide, 80 et 443 seuls
sur toutes les interfaces), un vrai Traefik devant Mailpit (404 fermé, 401 sans mot de passe, 200 avec, 403 hors de la liste), et, à
l'époque de l'ancienne page, un vrai Garage (`init.sh` deux fois de suite, un `PUT` et un `GET` signés avec la clé tirée,
une requête non signée refusée). Non vérifié : le parcours complet d'un service généré jusqu'à ce Garage, la route
Traefik avec un navigateur, et Podman.

### Stockage des projets (S3) et versions

Les projets ne vivent plus seulement dans un fichier choisi à la main : ils sont gardés dans un bucket S3 (Garage), chaque
enregistrement en est une **version**, et l'application rouvre toute seule le dernier projet ouvert. Deux modules de
`sb-app`, sans fenêtre, testés contre un faux serveur S3 et vérifiés contre un vrai Garage :

- **`s3.rs`** : un client S3 minimal (`put`, `get`, `list` paginé, `check`) en chemin (`<adresse>/<bucket>/<clé>`), requêtes
  signées en AWS Signature V4 (`sha2`, `hmac`, `ureq` ; pas de SDK, qui amènerait tokio). La signature est testée contre
  l'exemple publié dans la documentation d'AWS. Un 404 est une réponse (`None`), pas une erreur ; les autres statuts
  remontent avec le message du serveur.
- **`store.rs`** : où tout est rangé, et la logique des versions.

```text
bucket                                         cette machine
<id>/meta.json     nom, version, sha256        <id>/versions/000001.json …                    ~/.local/share/service-builder/state.json   derniers projets, dernier ouvert
                                               ~/.local/share/service-builder/projects/<id>.sb.json   copie de travail
                                               ~/.local/share/service-builder/open/<id>.lock   verrouillé par chaque fenêtre qui affiche le projet
                                               ~/.local/share/service-builder/garage/   le nœud Garage (données, secrets, journal)
```

- **L'identité** d'un projet est `<id>` : son nom en minuscules, chiffres et tirets, au moment où la machine l'a vu la
  première fois. Renommer le projet ne change pas son `<id>` (l'entrée de `state.json` retient le chemin du fichier) ;
  deux projets de même nom sont le même projet.
- **La copie de travail** est ce que lisent et écrivent l'éditeur et `sb` ; le bucket garde l'historique.
  Ouvrir un projet n'a pas besoin du réseau. Un fichier ouvert depuis ailleurs (Ctrl+O) garde son chemin ; un projet neuf
  ou la première sauvegarde d'un exemple en crée une dans `projects/`.
- **Une version** est créée par `Remote::push` quand le sha256 du fichier diffère de celui de `meta.json` : un fichier
  inchangé n'en fait pas. Les numéros ne font que monter, même si `meta.json` manque ou est en retard (on prend le plus
  grand entre lui et la liste des versions). La version est écrite avant `meta.json` : une panne entre les deux laisse au
  pire un doublon à la sauvegarde suivante, jamais une version perdue.
- **Ce que la machine sait du bucket** : `state.json` retient, par projet, le sha256 et le numéro de la dernière version
  écrite. `Store::unsynced` compare le fichier à lui : c'est ce qui allume « S3 · à enregistrer » dans la barre.
- **Restaurer** une ancienne version la met dans l'éditeur comme une modification non enregistrée : l'enregistrer en fait
  une nouvelle version, l'historique n'est jamais réécrit. Ce qui n'avait jamais été envoyé est envoyé avant, pour que la
  restauration ne le perde pas. `Store::pull` refuse d'écraser une copie qui a des changements que le bucket n'a pas,
  sauf `discard_local`.
- **Le Garage est interne** (`garage.rs`) : pas de réglage, pas de variable, pas d'adresse à donner. Son binaire statique
  voyage dans l'AppImage (`$APPDIR/usr/bin/garage`, mis là par `scripts/fetch-garage.sh` et `appimage.sh` ; `SB_GARAGE_BIN`
  le remplace pour le développement). `garage::ensure`, appelé par `Store::remote` (donc par l'application et
  `sb`), le démarre s'il ne répond pas (processus à part, groupe de processus propre : il survit à la fenêtre) et le prépare
  une fois : layout du nœud, clé importée avec des identifiants tirés au hasard (`secrets.json`, 0600), bucket, droits.
  Chaque étape regarde avant d'agir, un verrou (`ensure.lock`) empêche deux processus d'en lancer deux, et un fichier `ready`
  rend les appels suivants quasi gratuits (une connexion TCP). Ports `127.0.0.1:39000` (S3) et `39001` (RPC), jamais ouverts
  au réseau. `Store::configured` ne démarre rien : il dit seulement qu'il y a un Garage à démarrer, ce qui permet à
  l'application de rester utilisable sans lui.

**Dans la fenêtre.** Un enregistrement écrit la copie de travail, puis envoie une version sur un fil (`App::push`) ; un
échec réseau n'empêche pas d'enregistrer, il passe la pastille en « S3 · échec » et le fichier reste « à enregistrer ». Au
lancement, `App::with_context` rouvre `state.last`, ou le projet d'avant si une autre fenêtre l'affiche déjà (sauf `SB_NO_RESTORE`) ; une copie qui a changé pendant que
l'application était fermée est envoyée aussitôt. Quand un agent modifie le fichier, l'application le recharge et l'envoie
une fois qu'il n'a plus écrit depuis 20 secondes : une rafale de patchs fait une version. Quand un agent charge un autre
projet (`sb use`), `state.used` change et la fenêtre concernée l'ouvre à son tour, sauf s'il y a des modifications non
enregistrées. L'onglet **Projets** (`pages/projects.rs`, sans réglage : il dit seulement si le stockage est prêt) montre les versions du projet ouvert (Restaurer), les derniers
projets ouverts et ceux du bucket (Ouvrir).

**Plusieurs fenêtres, chacune son projet.** Les fenêtres partagent `state.json` mais aucune ne suit `state.last` :
chacune tient un verrou partagé sur `open/<id>.lock` tant qu'elle affiche le projet (`Local::hold`, relâché par le
système à la fermeture ou au plantage ; `Local::shown` le sonde). Au démarrage, `State::to_restore` prend le dernier
projet ouvert qu'aucune fenêtre n'affiche, puis les récents dans l'ordre. Enregistrer ou stocker (`Store::worked_on`)
remonte le projet dans les récents sans changer `state.last`, qui ne bouge qu'à l'ouverture d'un projet ou sur
`sb use`. Un `sb use` écrit `state.used` (`seq`, `from`, `to`) ; `Store::follows` désigne l'unique fenêtre qui
l'affiche : celle qui montrait `from`, sinon la dernière utilisée, et aucune si une fenêtre montre déjà `to`.

**Tout champ d'une étape se règle dans la fenêtre.** Le formulaire d'une étape vient du schéma JSON du modèle
(`stepform::specs`), donc tout champ y figure ; ceux qui portent une structure ont chacun leurs widgets, dans
`stepjson.rs` (cookies, conditions, jointures, curseur…) et `stepshape.rs` : valeur calculée par la base (`SqlExpr`,
éditée en arbre : colonne, valeur, calcul, comparaison, et/ou/non, est nul, selon le cas, premier non nul, période),
champs calculés, clés de regroupement, mesures, agrégats et sous-listes lus d'une autre table (une sous-liste se règle
comme une lecture, récursivement), disjoncteur d'un appel, événement et réponse d'un contrôle qui refuse, réponse à
un autre émetteur, période d'un quota. `stepjson::has_editor` dit lesquels, et un test refuse qu'un champ structuré
reste sans éditeur (il ne se réglerait alors que par `sb patch`). Une valeur pas encore choisie s'écrit `?` dans la
forme texte d'une expression (`stepform`), pour qu'une opération se construise opérande par opérande.

**Configurateur GraphQL** (`pages/graphql.rs`, `Page::Graphql`). Une page par service, ouverte depuis son inspecteur
ou depuis un problème dont le pointeur passe par `graphql*` : à gauche la configuration (rôles des tables et des
mutations, ou sources et requêtes racines d'une passerelle), à droite le schéma lu dans les fichiers générés. Les
contrôles ne modifient rien en dessinant : chacun pousse un changement (`Edit`) appliqué au service en une fois après
le dessin. Les listes et dictionnaires (rôles, paramètres, valeurs d'énumération) se saisissent en texte
(`a, b` et `clé=valeur, …`).

**Copier un service entre les fenêtres** (`transfer.rs`). `copy` sort un service de son projet avec ses topics
(ceux qu'il produit, et ceux que son JSON nomme : consumers, étapes `publish`…) et la fermeture des schémas nommés ;
les références sont lues dans le JSON du service (tout texte égal au nom d'un topic ou d'un schéma), donc un nouveau
type d'étape est suivi sans rien changer, au prix parfois d'un schéma de trop. La copie est écrite dans
`copied.json` du dossier de l'application ; chaque fenêtre en surveille la date (`App::watch_copied`, toutes les 2 s)
et propose de la coller. `paste` monte la copie en un mini-projet, y renomme avec `rename::*` ce qui porte le nom
d'un élément différent du projet d'arrivée (schémas jusqu'au point fixe, topics, service), réutilise ce qui est
identique (le service est ajouté aux producteurs d'un topic partagé), donne des ports libres et pose le tout sous le
graphe existant.

**Pour les agents** (`agent.rs`). Une commande sans `-p` travaille sur le dernier projet ouvert ; sans aucun, elle
répond par une erreur qui dit quoi faire. `sb projects` cherche dans le bucket et sur la machine (id, nom, dernière
version, où), `sb use` choisit un projet par id, nom exact ou texte que lui seul contient (et une `--version`) : il
devient le projet courant, que la fenêtre affiche aussi. `sb versions` et `sb save` lisent et écrivent l'historique du
projet courant.

### Un export porte son JSON

`export_project` écrit, à côté du code, `<id>.sb.json` : le projet dont il vient, que `Ouvrir` relit tel quel. Sa version de
format (`schemaVersion`, migrée à l'ouverture) est celle du modèle ; l'historique des enregistrements, lui, est dans le
bucket.

### Installer l'application

La CI ne construit plus l'application. `scripts/install-local.sh` compile en release, fabrique l'AppImage
(`scripts/appimage.sh`, qui y met aussi le binaire Garage) et remplace `~/Applications/Service.Builder.AppImage` (écriture à côté puis `mv` : jamais un
fichier à moitié écrit sous le vrai nom). La version est dans `Cargo.toml` et suivie par `Cargo.lock` :
`scripts/release.mjs` les change ensemble, à la main (`bump <minor|normal|major>`) : la CI ne fait que tester. Il n'y a plus de mise à jour automatique dans l'application : une
installation à jour est celle que ce script vient de poser.

## Feuille de route (idées, par ordre d'intérêt)

1. **Exécuter pour de bon** : un test d'intégration du code généré contre un broker.
2. Modèles prêts à l'emploi : saga avec compensation, CQRS, inbox (déduplication côté consumer), entités et requêtes métier.
3. Évolution de schéma : détecter les changements incompatibles par rapport à une version publiée.
4. Autres cibles de sérialisation (Avro/JSON + schema registry), persistance (SQL), observabilité (OpenTelemetry).
5. Internationalisation de l'interface.
