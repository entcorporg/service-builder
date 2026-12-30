//! The demo project loaded by "New project" and used as the main test fixture.
//!
//! Flow: `Orders.CreateOrder` publishes `orders.created`; `Payments` consumes it and
//! publishes `payments.completed` or `payments.failed`; `Notifications` reacts and, on
//! failure, calls `Orders.CancelOrder` over gRPC.

use serde_json::Value;

use crate::project::*;

fn field(name: &str, ty: FieldType) -> Field {
    Field::new(name, ty)
}

fn msg_field(name: &str, message: &str) -> Field {
    field(
        name,
        FieldType::Message {
            name: message.into(),
        },
    )
}

fn message(name: &str, fields: Vec<Field>) -> Message {
    Message {
        name: name.into(),
        kind: MessageKind::Proto,
        fields,
    }
}

fn api(name: &str, fields: Vec<Field>) -> Message {
    Message {
        kind: MessageKind::Api,
        ..message(name, fields)
    }
}

fn event(name: &str, fields: Vec<Field>) -> Message {
    Message {
        kind: MessageKind::Event,
        ..message(name, fields)
    }
}

fn topic(name: &str, message: &str, key: &str, producer: &str, x: f64, y: f64) -> Topic {
    Topic {
        name: name.into(),
        message: message.into(),
        partitions: 3,
        replication_factor: 1,
        key_field: Some(key.into()),
        producers: vec![producer.into()],
        position: Position { x, y },
    }
}

fn path(p: &str) -> Expr {
    Expr::Path { path: p.into() }
}

fn lit(v: impl Into<Value>) -> Expr {
    Expr::Literal { value: v.into() }
}

/// A new random UUID, the typed operation (no Rust).
fn new_uuid() -> Expr {
    call(Func::NewUuid, vec![])
}

fn call(func: Func, args: Vec<Expr>) -> Expr {
    Expr::Call { func, args }
}

fn template(text: &str) -> Expr {
    Expr::Template {
        template: text.into(),
    }
}

fn raw(code: &str) -> Expr {
    Expr::Raw { code: code.into() }
}

fn set(field: &str, value: Expr) -> Assignment {
    Assignment {
        field: field.into(),
        value,
    }
}

fn orders_table() -> Table {
    let mut order_id = Column::new("order_id", ColumnType::String);
    order_id.primary_key = true;
    let mut status = Column::new("status", ColumnType::String);
    status.default = Some("'PENDING'".into());
    let mut created_at = Column::new("created_at", ColumnType::Timestamp);
    created_at.default = Some("now()".into());
    Table::new(
        "orders",
        vec![
            order_id,
            Column::new("amount", ColumnType::Int64),
            status,
            created_at,
        ],
    )
}

pub fn orders() -> Project {
    let string = || FieldType::String;
    let mut items = field("items", string());
    items.repeated = true;
    let mut note = field("note", string());
    note.optional = true;

    let mut p = Project::new("Orders Demo");
    p.messages = vec![
        message(
            "Customer",
            vec![field("id", string()), field("name", string())],
        ),
        message(
            "CreateOrderRequest",
            vec![
                msg_field("customer", "Customer"),
                field("amount", FieldType::Int64),
                items.clone(),
            ],
        ),
        message(
            "CreateOrderResponse",
            vec![field("order_id", string()), field("status", string()), note],
        ),
        message(
            "CancelOrderRequest",
            vec![field("order_id", string()), field("reason", string())],
        ),
        message("CancelOrderResponse", vec![field("status", string())]),
        event(
            "OrderCreated",
            vec![
                field("order_id", string()),
                msg_field("customer", "Customer"),
                field("amount", FieldType::Int64),
                items,
            ],
        ),
        event(
            "PaymentCompleted",
            vec![field("order_id", string()), field("reference", string())],
        ),
        event(
            "PaymentFailed",
            vec![field("order_id", string()), field("reason", string())],
        ),
        api(
            "PlaceOrderBody",
            vec![field("amount", FieldType::Int64), {
                let mut f = field("items", string());
                f.repeated = true;
                f
            }],
        ),
        api("GetOrderRequest", vec![field("order_id", string())]),
        api(
            "OrderView",
            vec![field("order_id", string()), field("status", string())],
        ),
    ];
    p.topics = vec![
        topic(
            "orders.created",
            "OrderCreated",
            "order_id",
            "Orders",
            230.0,
            120.0,
        ),
        topic(
            "payments.completed",
            "PaymentCompleted",
            "order_id",
            "Payments",
            690.0,
            30.0,
        ),
        topic(
            "payments.failed",
            "PaymentFailed",
            "order_id",
            "Payments",
            690.0,
            200.0,
        ),
    ];

    let orders = Service {
        name: "Orders".into(),
        port: 50051,
        position: Position { x: 0.0, y: 120.0 },
        kind: ServiceKind::Standard,
        templates: vec![],
        senders: vec![],
        realtime: None,
        challenge: None,
        compression: false,
        graphql: false,
        graphql_sources: Vec::new(),
        graphql_path: None,
        graphql_tenant_claim: None,
        graphql_forward_headers: Vec::new(),
        graphql_roots: Vec::new(),
        graphql_mutation_roles: Default::default(),
        fragments: Vec::new(),
        jwks_publish: None,
        mail_failure_topic: None,
        rpcs: vec![
            Rpc {
                name: "CreateOrder".into(),
                request: "CreateOrderRequest".into(),
                response: "CreateOrderResponse".into(),
                steps: vec![
                    Step::Let {
                        id: "o1".into(),
                        name: "order_id".into(),
                        value_type: FieldType::String,
                        optional: false,
                        repeated: false,
                        mutable: false,
                        value: new_uuid(),
                        metric: None,
                    },
                    Step::Log {
                        id: "o2".into(),
                        level: LogLevel::Info,
                        message: "creating order {order_id} for {input.customer.name}".into(),
                        metric: None,
                    },
                    Step::Publish {
                        id: "o3".into(),
                        topic: "orders.created".into(),
                        payload: vec![
                            set("order_id", path("order_id")),
                            set("customer", path("input.customer")),
                            set("amount", path("input.amount")),
                            set("items", path("input.items")),
                        ],
                        metric: None,
                    },
                    Step::Respond {
                        id: "o4".into(),
                        fields: vec![
                            set("order_id", path("order_id")),
                            set("status", lit("PENDING")),
                            set("note", path("input.customer.name")),
                        ],
                        status: None,
                        cookies: vec![],
                        headers: vec![],
                        metric: None,
                    },
                ],
            },
            Rpc {
                name: "CancelOrder".into(),
                request: "CancelOrderRequest".into(),
                response: "CancelOrderResponse".into(),
                steps: vec![
                    Step::Log {
                        id: "c1".into(),
                        level: LogLevel::Warn,
                        message: "cancelling order {input.order_id}: {input.reason}".into(),
                        metric: None,
                    },
                    Step::Respond {
                        id: "c2".into(),
                        fields: vec![set("status", lit("CANCELLED"))],
                        status: None,
                        cookies: vec![],
                        headers: vec![],
                        metric: None,
                    },
                ],
            },
        ],
        http_port: Some(8081),
        tables: vec![orders_table()],
        dropped_tables: vec![],
        search_indexes: vec![],
        memory: None,
        routes: vec![
            Route {
                response_format: Default::default(),
                body_format: Default::default(),
                csv_mode: Default::default(),
                internal: false,
                name: "place_order".into(),
                method: HttpMethod::Post,
                path: "/orders".into(),
                request: "PlaceOrderBody".into(),
                response: "OrderView".into(),
                status: 201,
                steps: vec![
                    // At most 100 orders a minute for the whole service.
                    Step::RateLimit {
                        code: None,
                        message: None,
                        id: "h8".into(),
                        key: lit("place_order"),
                        max: 100,
                        window_secs: 60,
                        shared: false,
                        metric: None,
                    },
                    Step::Branch {
                        id: "h0".into(),
                        condition: Condition::Compare {
                            left: Expr::Path {
                                path: "input.amount".into(),
                            },
                            op: CmpOp::Le,
                            right: lit(0),
                        },
                        then: vec![Step::Fail {
                            id: "h7".into(),
                            status: 400,
                            message: "the amount must be positive".into(),
                            code: None,
                            params: vec![],
                            retry_after: None,
                            publish: None,
                            metric: None,
                        }],
                        otherwise: vec![],
                        metric: None,
                    },
                    Step::Let {
                        id: "h1".into(),
                        name: "order_id".into(),
                        value_type: FieldType::String,
                        optional: false,
                        repeated: false,
                        mutable: false,
                        value: new_uuid(),
                        metric: None,
                    },
                    Step::Sql {
                        found_bind: None,
                        lock: None,
                        id: "h5".into(),
                        op: SqlOp::Insert,
                        table: "orders".into(),
                        bind: None,
                        columns: vec![],
                        many: false,
                        into: None,
                        conditions: vec![],
                        values: vec![
                            set("order_id", path("order_id")),
                            set("amount", path("input.amount")),
                        ],
                        order_by: None,
                        descending: false,
                        limit: None,
                        missing: None,
                        joins: vec![],
                        column_as: Default::default(),
                        then_by: vec![],
                        order_from: None,
                        limit_from: None,
                        offset: None,
                        cursor: vec![],
                        total_bind: None,
                        filter: None,
                        more_bind: None,
                        last_bind: None,
                        conflict: vec![],
                        computed: vec![],
                        aggregates: vec![],
                        children: vec![],
                        group_by: vec![],
                        measures: vec![],
                        dictionary: false,
                        on_conflict: vec![],
                        metric: None,
                    },
                    Step::Publish {
                        id: "h2".into(),
                        topic: "orders.created".into(),
                        payload: vec![
                            set("order_id", path("order_id")),
                            set("amount", path("input.amount")),
                            set("items", path("input.items")),
                        ],
                        metric: None,
                    },
                    Step::Respond {
                        id: "h3".into(),
                        fields: vec![
                            set("order_id", path("order_id")),
                            set("status", lit("PENDING")),
                        ],
                        status: Some(201),
                        // Remembers the last order for the front: not readable by scripts.
                        cookies: vec![{
                            let mut c = Cookie::new("last_order", path("order_id"));
                            c.max_age_secs = Some(3600);
                            c
                        }],
                        headers: vec![],
                        metric: None,
                    },
                ],
            },
            Route {
                response_format: Default::default(),
                body_format: Default::default(),
                csv_mode: Default::default(),
                internal: false,
                name: "get_order".into(),
                method: HttpMethod::Get,
                path: "/orders/{order_id}".into(),
                request: "GetOrderRequest".into(),
                response: "OrderView".into(),
                status: 200,
                steps: vec![
                    Step::Sql {
                        found_bind: None,
                        lock: None,
                        id: "h6".into(),
                        op: SqlOp::Select,
                        table: "orders".into(),
                        bind: Some("order".into()),
                        columns: vec!["order_id".into(), "status".into()],
                        many: false,
                        into: None,
                        conditions: vec![SqlCondition {
                            or: Vec::new(),
                            ignore_accents: false,
                            optional: false,
                            column: "order_id".into(),
                            op: CmpOp::Eq,
                            value: path("input.order_id"),
                            test: Default::default(),
                        }],
                        values: vec![],
                        order_by: None,
                        descending: false,
                        limit: None,
                        missing: None,
                        joins: vec![],
                        column_as: Default::default(),
                        then_by: vec![],
                        order_from: None,
                        limit_from: None,
                        offset: None,
                        cursor: vec![],
                        total_bind: None,
                        filter: None,
                        more_bind: None,
                        last_bind: None,
                        conflict: vec![],
                        computed: vec![],
                        aggregates: vec![],
                        children: vec![],
                        group_by: vec![],
                        measures: vec![],
                        dictionary: false,
                        on_conflict: vec![],
                        metric: None,
                    },
                    Step::Respond {
                        id: "h4".into(),
                        fields: vec![
                            set("order_id", path("order.order_id")),
                            set("status", path("order.status")),
                        ],
                        status: None,
                        cookies: vec![],
                        headers: vec![],
                        metric: None,
                    },
                ],
            },
        ],
        consumers: vec![],
        jobs: vec![Job {
            name: "heartbeat".into(),
            every_secs: 3600,
            steps: vec![Step::Log {
                id: "j1".into(),
                level: LogLevel::Info,
                message: "orders service is running".into(),
                metric: None,
            }],
        }],
    };

    let payments = Service {
        name: "Payments".into(),
        port: 50052,
        jobs: vec![],
        position: Position { x: 460.0, y: 120.0 },
        kind: ServiceKind::Standard,
        templates: vec![],
        senders: vec![],
        realtime: None,
        challenge: None,
        compression: false,
        graphql: false,
        graphql_sources: Vec::new(),
        graphql_path: None,
        graphql_tenant_claim: None,
        graphql_forward_headers: Vec::new(),
        graphql_roots: Vec::new(),
        graphql_mutation_roles: Default::default(),
        fragments: Vec::new(),
        jwks_publish: None,
        mail_failure_topic: None,
        rpcs: vec![],
        http_port: None,
        routes: vec![],
        tables: vec![],
        dropped_tables: vec![],
        search_indexes: vec![],
        memory: None,
        consumers: vec![Consumer {
            name: "on_order_created".into(),
            topic: "orders.created".into(),
            group_id: None,
            // Kafka delivers at least once: an order is approved once, however many times it arrives.
            idempotent_on: Some("order_id".into()),
            retry: None,
            mail: None,
            steps: vec![
                Step::Let {
                    id: "p1".into(),
                    name: "approved".into(),
                    value_type: FieldType::Bool,
                    optional: false,
                    repeated: false,
                    mutable: false,
                    value: raw("input.amount < 100_000"),
                    metric: None,
                },
                Step::Branch {
                    id: "p2".into(),
                    condition: Condition::Compare {
                        left: path("approved"),
                        op: CmpOp::Eq,
                        right: lit(true),
                    },
                    then: vec![Step::Publish {
                        id: "p3".into(),
                        topic: "payments.completed".into(),
                        payload: vec![
                            set("order_id", path("input.order_id")),
                            set("reference", new_uuid()),
                        ],
                        metric: None,
                    }],
                    otherwise: vec![Step::Publish {
                        id: "p4".into(),
                        topic: "payments.failed".into(),
                        payload: vec![
                            set("order_id", path("input.order_id")),
                            set("reason", lit("amount over the card limit")),
                        ],
                        metric: None,
                    }],
                    metric: None,
                },
            ],
        }],
    };

    let notifications = Service {
        name: "Notifications".into(),
        port: 50053,
        jobs: vec![],
        position: Position { x: 920.0, y: 120.0 },
        kind: ServiceKind::Standard,
        templates: vec![],
        senders: vec![],
        realtime: None,
        challenge: None,
        compression: false,
        graphql: false,
        graphql_sources: Vec::new(),
        graphql_path: None,
        graphql_tenant_claim: None,
        graphql_forward_headers: Vec::new(),
        graphql_roots: Vec::new(),
        graphql_mutation_roles: Default::default(),
        fragments: Vec::new(),
        jwks_publish: None,
        mail_failure_topic: None,
        rpcs: vec![],
        http_port: None,
        routes: vec![],
        tables: vec![],
        dropped_tables: vec![],
        search_indexes: vec![],
        memory: None,
        consumers: vec![
            Consumer {
                name: "on_payment_completed".into(),
                topic: "payments.completed".into(),
                group_id: None,
                idempotent_on: None,
                retry: None,
                mail: None,
                steps: vec![Step::Log {
                    id: "n1".into(),
                    level: LogLevel::Info,
                    message: "order {input.order_id} paid (ref {input.reference})".into(),
                    metric: None,
                }],
            },
            Consumer {
                name: "on_payment_failed".into(),
                topic: "payments.failed".into(),
                group_id: None,
                idempotent_on: Some("order_id".into()),
                retry: None,
                mail: None,
                steps: vec![
                    Step::CallRpc {
                        id: "n2".into(),
                        service: "Orders".into(),
                        method: "CancelOrder".into(),
                        request: vec![
                            set("order_id", path("input.order_id")),
                            set("reason", path("input.reason")),
                        ],
                        bind: Some("cancelled".into()),
                        // Orders is asked to cancel; while it fails, the event waits (and is retried) instead of piling calls on it.
                        circuit: Some(CircuitConfig::default()),
                        max_concurrent: None,
                        metric: None,
                    },
                    Step::Log {
                        id: "n3".into(),
                        level: LogLevel::Warn,
                        message: "order {input.order_id} is now {cancelled.status}".into(),
                        metric: None,
                    },
                ],
            },
        ],
    };

    p.services = vec![orders, payments, notifications];
    p.freeze_field_numbers();
    p
}

/// Adds to the first service the consumption of a single-use token, the way e-mail verification and
/// password reset do it: the hash of the token is looked up and the row is marked used **in one statement**
/// (`UPDATE ... RETURNING`), so two requests racing with the same token cannot both win.
pub fn add_single_use_token(p: &mut Project) {
    let string = || FieldType::String;
    p.messages
        .push(api("VerifyBody", vec![field("token", string())]));
    p.messages
        .push(api("VerifiedView", vec![field("account_id", string())]));

    let mut token_hash = Column::new("token_hash", ColumnType::String);
    token_hash.primary_key = true;
    let mut used = Column::new("used", ColumnType::Bool);
    used.default = Some("false".into());
    let mut new_email = Column::new("new_email", ColumnType::String);
    new_email.nullable = true;
    let service = &mut p.services[0];
    service.tables.push(Table::new(
        "auth_tokens",
        vec![
            token_hash,
            Column::new("kind", ColumnType::String),
            used,
            Column::new("expires_at", ColumnType::Timestamp),
            Column::new("account_id", ColumnType::String),
            new_email,
        ],
    ));
    service.routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "verify_email".into(),
        method: HttpMethod::Post,
        path: "/verify-email".into(),
        request: "VerifyBody".into(),
        response: "VerifiedView".into(),
        status: 200,
        steps: vec![
            Step::Sha256 {
                id: "t1".into(),
                input: path("input.token"),
                bind: "token_hash".into(),
                metric: None,
            },
            // Unknown, expired or already used: the same answer, whichever it is.
            Step::Sql {
                found_bind: None,
                lock: None,
                id: "t2".into(),
                op: SqlOp::Update,
                table: "auth_tokens".into(),
                bind: Some("consumed".into()),
                columns: vec!["account_id".into(), "new_email".into()],
                many: false,
                into: None,
                conditions: vec![
                    SqlCondition {
                        or: Vec::new(),
                        ignore_accents: false,
                        optional: false,
                        column: "token_hash".into(),
                        op: CmpOp::Eq,
                        value: path("token_hash"),
                        test: Default::default(),
                    },
                    SqlCondition {
                        or: Vec::new(),
                        ignore_accents: false,
                        optional: false,
                        column: "kind".into(),
                        op: CmpOp::Eq,
                        value: lit("email"),
                        test: Default::default(),
                    },
                    SqlCondition {
                        or: Vec::new(),
                        ignore_accents: false,
                        optional: false,
                        column: "used".into(),
                        op: CmpOp::Eq,
                        value: lit(false),
                        test: Default::default(),
                    },
                    SqlCondition {
                        or: Vec::new(),
                        ignore_accents: false,
                        optional: false,
                        column: "expires_at".into(),
                        op: CmpOp::Gt,
                        value: Expr::Now,
                        test: Default::default(),
                    },
                ],
                values: vec![set("used", lit(true))],
                order_by: None,
                descending: false,
                limit: None,
                missing: Some(SqlMissing {
                    status: 400,
                    message: "invalid or expired token".into(),
                    code: None,
                    params: vec![],
                }),
                joins: vec![],
                column_as: Default::default(),
                then_by: vec![],
                order_from: None,
                limit_from: None,
                offset: None,
                cursor: vec![],
                total_bind: None,
                filter: None,
                more_bind: None,
                last_bind: None,
                conflict: vec![],
                computed: vec![],
                aggregates: vec![],
                children: vec![],
                group_by: vec![],
                measures: vec![],
                dictionary: false,
                on_conflict: vec![],
                metric: None,
            },
            Step::Respond {
                id: "t3".into(),
                fields: vec![set("account_id", path("consumed.account_id"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Adds to the first service the job that purges the tokens that expired, every 7 minutes. It needs the
/// `auth_tokens` table of [`add_single_use_token`]. A `DELETE` of what expired is safe to run on every instance.
pub fn add_cleaner_job(p: &mut Project) {
    p.services[0].jobs.push(Job {
        name: "cleaner".into(),
        every_secs: 420,
        steps: vec![
            Step::Log {
                id: "c1".into(),
                level: LogLevel::Debug,
                message: "purging the expired tokens".into(),
                metric: None,
            },
            Step::Sql {
                found_bind: None,
                lock: None,
                id: "c2".into(),
                op: SqlOp::Delete,
                table: "auth_tokens".into(),
                bind: None,
                columns: vec![],
                many: false,
                into: None,
                conditions: vec![SqlCondition {
                    or: Vec::new(),
                    ignore_accents: false,
                    optional: false,
                    column: "expires_at".into(),
                    op: CmpOp::Le,
                    value: Expr::Now,
                    test: Default::default(),
                }],
                values: vec![],
                order_by: None,
                descending: false,
                limit: None,
                missing: None,
                joins: vec![],
                column_as: Default::default(),
                then_by: vec![],
                order_from: None,
                limit_from: None,
                offset: None,
                cursor: vec![],
                total_bind: None,
                filter: None,
                more_bind: None,
                last_bind: None,
                conflict: vec![],
                computed: vec![],
                aggregates: vec![],
                children: vec![],
                group_by: vec![],
                measures: vec![],
                dictionary: false,
                on_conflict: vec![],
                metric: None,
            },
        ],
    });
}

/// Gives the first service a fragment, `start_note`, and plays it at the start of the job of [`add_cleaner_job`]: the
/// steps written once that the handlers of the service share.
pub fn add_fragments(p: &mut Project) {
    let svc = &mut p.services[0];
    svc.fragments.push(Fragment {
        name: "start_note".into(),
        steps: vec![Step::Log {
            id: "n1".into(),
            level: LogLevel::Debug,
            message: "a task of the service starts".into(),
            metric: None,
        }],
    });
    if let Some(job) = svc.jobs.iter_mut().find(|j| j.name == "cleaner") {
        job.steps.insert(
            0,
            Step::Include {
                id: "c0".into(),
                fragment: "start_note".into(),
            },
        );
    }
}

/// Adds to the first service a webhook signed like Stripe's: no session, authenticated by the HMAC of the
/// raw body in `Stripe-Signature`, with a 5 minute clock tolerance against replays.
pub fn add_stripe_webhook(p: &mut Project) {
    p.messages.push(api(
        "StripeEvent",
        vec![
            field("id", FieldType::String),
            field("event_type", FieldType::String),
        ],
    ));
    p.messages
        .push(api("WebhookAck", vec![field("received", FieldType::Bool)]));
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "stripe_webhook".into(),
        method: HttpMethod::Post,
        path: "/webhook/stripe".into(),
        request: "StripeEvent".into(),
        response: "WebhookAck".into(),
        status: 200,
        steps: vec![
            Step::VerifyHmac {
                id: "w1".into(),
                header: "Stripe-Signature".into(),
                secret_env: "STRIPE_WEBHOOK_SECRET".into(),
                tolerance_secs: 300,
                metric: None,
            },
            Step::Log {
                id: "w2".into(),
                level: LogLevel::Info,
                message: "stripe event {input.event_type} ({input.id})".into(),
                metric: None,
            },
            Step::Respond {
                id: "w3".into(),
                fields: vec![set("received", lit(true))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Adds to the first service a route that archives the exact bytes it received in a bucket: the field `raw` takes the
/// body in base64 (`rawBody`) and `objectPut` stores it. Needs `add_stripe_webhook` (the answer schema).
pub fn add_raw_archive(p: &mut Project) {
    let mut raw = field("raw", FieldType::String);
    raw.source = Some(RequestSource::RawBody);
    p.messages.push(api("ArchiveEvent", vec![raw]));
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "archive_event".into(),
        method: HttpMethod::Post,
        path: "/webhook/archive".into(),
        request: "ArchiveEvent".into(),
        response: "WebhookAck".into(),
        status: 200,
        steps: vec![
            Step::ObjectPut {
                id: "a1".into(),
                bucket_env: "ARCHIVE_BUCKET".into(),
                key: lit("events/last.json"),
                body: path("input.raw"),
                content_type: lit("application/json"),
                concurrency_group: None,
                max_concurrent: None,
                metric: None,
            },
            Step::Respond {
                id: "a2".into(),
                fields: vec![set("received", lit(true))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Adds to the first service a route that seals a text with AES-256-GCM and opens it again, with a key of the
/// environment (`NOTES_KEY`): what a TOTP secret goes through before it is stored.
pub fn add_sealed_text(p: &mut Project) {
    p.messages
        .push(api("SealBody", vec![field("text", FieldType::String)]));
    p.messages.push(api(
        "SealedView",
        vec![
            field("sealed", FieldType::String),
            field("opened", FieldType::String),
        ],
    ));
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "seal_text".into(),
        method: HttpMethod::Post,
        path: "/notes/seal".into(),
        request: "SealBody".into(),
        response: "SealedView".into(),
        status: 200,
        steps: vec![
            Step::Encrypt {
                id: "e1".into(),
                key_env: "NOTES_KEY".into(),
                input: path("input.text"),
                bind: "sealed".into(),
                metric: None,
            },
            Step::Decrypt {
                id: "e2".into(),
                key_env: "NOTES_KEY".into(),
                input: path("sealed"),
                bind: "opened".into(),
                metric: None,
            },
            Step::Respond {
                id: "e3".into(),
                fields: vec![set("sealed", path("sealed")), set("opened", path("opened"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Adds to the first service a route whose request has the other rules, in an object and in a list: a date, closed lists (its own
/// values, the currencies, the time zones), numbers within bounds, a pattern, bar codes, texts normalized before they are checked,
/// a message of its own. An RPC checks what it receives too, and the project answers in French.
pub fn add_field_rules(p: &mut Project) {
    let ruled = |name: &str, ty: FieldType, rules: Vec<Rule>| {
        let mut f = field(name, ty);
        f.rules = rules;
        f
    };
    let text = |name: &str, rule: Rule| ruled(name, FieldType::String, vec![rule]);
    let range =
        |min: serde_json::Number, exclusive_min: bool, max_decimals: Option<u32>| Rule::Range {
            min: Some(min),
            max: None,
            exclusive_min,
            exclusive_max: false,
            max_decimals,
        };
    let mut ship_on = text(
        "ship_on",
        Rule::Date {
            min: Some("2020-01-01".into()),
            max: None,
        },
    );
    ship_on.optional = true;
    let mut currency = text(
        "currency",
        Rule::OneOf {
            values: vec![],
            list: Some(KnownList::Currencies),
        },
    );
    currency.normalize = vec![Normalize::Trim, Normalize::Upper];
    let time_zone = text(
        "time_zone",
        Rule::OneOf {
            values: vec![],
            list: Some(KnownList::TimeZones),
        },
    );
    let mut references = text(
        "references",
        Rule::Pattern {
            pattern: "[A-Z]{2}-[0-9]{1,8}".into(),
        },
    );
    references.repeated = true;
    let mut quantity = ruled(
        "quantity",
        FieldType::Int32,
        vec![range(1.into(), false, None)],
    );
    quantity.rule_messages = [("range".to_string(), "au moins un article".to_string())].into();
    let mut barcode = text("barcode", Rule::Gtin);
    barcode.optional = true;
    let mut lines = msg_field("lines", "ParcelLine");
    lines.repeated = true;
    p.messages.push(api(
        "ParcelLine",
        vec![
            quantity,
            ruled(
                "weight_kg",
                FieldType::Double,
                vec![range(0.into(), true, Some(3))],
            ),
            barcode,
            text(
                "unit",
                Rule::OneOf {
                    values: vec!["piece".into(), "box".into()],
                    list: None,
                },
            ),
        ],
    ));
    p.messages.push(api(
        "ParcelBody",
        vec![ship_on, currency, time_zone, references, lines],
    ));
    p.messages
        .push(api("ParcelAck", vec![field("currency", FieldType::String)]));
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "create_parcel".into(),
        method: HttpMethod::Post,
        path: "/parcels".into(),
        request: "ParcelBody".into(),
        response: "ParcelAck".into(),
        status: 201,
        steps: vec![Step::Respond {
            id: "parcel1".into(),
            fields: vec![set("currency", path("input.currency"))],
            status: None,
            cookies: vec![],
            headers: vec![],
            metric: None,
        }],
    });
    if let Some(reason) = p
        .messages
        .iter_mut()
        .find(|m| m.name == "CancelOrderRequest")
        .and_then(|m| m.fields.iter_mut().find(|f| f.name == "reason"))
    {
        reason.rules = vec![Rule::Length { min: 1, max: 500 }];
        reason.normalize = vec![Normalize::Trim];
    }
    p.validation.language = Some(Language::Fr);
}

/// Adds to the first service a sign-up route whose request carries rules: an e-mail, a password of 10 to 128
/// characters (the bound that keeps a huge one away from argon2), an optional SIREN, SIRET and VAT number, a list of contact
/// e-mails and a nested company. The route reads none of them by hand: the generated handler checks them
/// before any step runs.
pub fn add_signup(p: &mut Project) {
    let string = || FieldType::String;
    let ruled = |name: &str, rules: Vec<Rule>| {
        let mut f = field(name, string());
        f.rules = rules;
        f
    };
    let mut siren = ruled("siren", vec![Rule::Siren]);
    siren.optional = true;
    let mut siret = ruled("siret", vec![Rule::Length { min: 0, max: 20 }, Rule::Siret]);
    siret.optional = true;
    let mut vat_number = ruled("vat_number", vec![Rule::VatNumber]);
    vat_number.optional = true;
    let mut contacts = ruled("contacts", vec![Rule::Email]);
    contacts.repeated = true;
    let company = msg_field("company", "SignupCompany");
    p.messages.push(api(
        "SignupCompany",
        vec![ruled("name", vec![Rule::Length { min: 1, max: 100 }])],
    ));
    p.messages.push(api(
        "SignupBody",
        vec![
            ruled("email", vec![Rule::Email]),
            ruled("password", vec![Rule::Length { min: 10, max: 128 }]),
            siren,
            contacts,
            company,
            siret,
            vat_number,
        ],
    ));
    p.messages
        .push(api("SignupAck", vec![field("email", string())]));
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "signup".into(),
        method: HttpMethod::Post,
        path: "/signup".into(),
        request: "SignupBody".into(),
        response: "SignupAck".into(),
        status: 201,
        steps: vec![
            // Before the hash: a password that a dictionary or a breach already knows is not worth hashing.
            Step::PasswordStrength {
                id: "s0".into(),
                password: path("input.password"),
                min_score: DEFAULT_MIN_PASSWORD_SCORE,
                inputs: vec![path("input.email")],
                refuse_breached: true,
                min_length: None,
                max_length: None,
                code: None,
                bind: None,
                concurrency_group: None,
                max_concurrent: None,
                metric: None,
            },
            Step::HashPassword {
                id: "s1".into(),
                input: path("input.password"),
                bind: "password_hash".into(),
                weakness: None,
                concurrency_group: None,
                max_concurrent: None,
                metric: None,
            },
            Step::Respond {
                id: "s2".into(),
                fields: vec![set("email", path("input.email"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Adds to the first service a proof-of-work challenge (`GET /challenge`) and a contact form that checks it before it reads
/// anything else: the visitor's browser computes for a moment, a robot does the same for every form it sends. The solution
/// comes with the form, in its `challenge` field.
pub fn add_challenge(p: &mut Project) {
    let string = || FieldType::String;
    let mut email = field("email", string());
    email.rules = vec![Rule::Email];
    let mut text = field("message", string());
    text.rules = vec![Rule::Length { min: 1, max: 2000 }];
    p.messages.push(api(
        "ContactBody",
        vec![email, text, field("challenge", string())],
    ));
    p.messages
        .push(api("ContactAck", vec![field("received", FieldType::Bool)]));
    p.services[0].challenge = Some(ChallengeConfig::default());
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "contact".into(),
        method: HttpMethod::Post,
        path: "/contact".into(),
        request: "ContactBody".into(),
        response: "ContactAck".into(),
        status: 202,
        steps: vec![
            // First: nothing is read, nothing is stored, until a browser has spent its moment.
            Step::VerifyChallenge {
                id: "c1".into(),
                payload: path("input.challenge"),
                metric: None,
            },
            Step::Respond {
                id: "c2".into(),
                fields: vec![set("received", lit(true))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Adds to the first service the tables of an order's lines and shipments: a composite primary key, a composite
/// foreign key with a `CASCADE`, a `UNIQUE` constraint, an index and a `jsonb` column.
pub fn add_shipments(p: &mut Project) {
    let key = |name: &str, ty| {
        let mut c = Column::new(name, ty);
        c.primary_key = true;
        c
    };
    let lines = Table::new(
        "order_lines",
        vec![
            key("order_id", ColumnType::String),
            key("line_no", ColumnType::Int32),
            Column::new("sku", ColumnType::String),
        ],
    );
    let mut id = key("id", ColumnType::Uuid);
    id.default = Some("gen_random_uuid()".into());
    let mut payload = Column::new("payload", ColumnType::Jsonb);
    payload.default = Some("'{}'::jsonb".into());
    let mut shipments = Table::new(
        "shipments",
        vec![
            id,
            Column::new("order_id", ColumnType::String),
            Column::new("line_no", ColumnType::Int32),
            payload,
        ],
    );
    shipments.foreign_keys.push(ForeignKey {
        name: "shipments_line_fk".into(),
        columns: vec!["order_id".into(), "line_no".into()],
        ref_table: "order_lines".into(),
        ref_columns: vec!["order_id".into(), "line_no".into()],
        on_delete: ReferentialAction::Cascade,
        on_update: ReferentialAction::NoAction,
    });
    shipments.uniques.push(UniqueConstraint {
        name: "shipments_line_uq".into(),
        columns: vec!["order_id".into(), "line_no".into()],
    });
    shipments.indexes.push(Index {
        name: "shipments_order_idx".into(),
        columns: vec!["order_id".into()],
        unique: false,
    });
    p.services[0].tables.extend([lines, shipments]);
}

/// The sample with every feature added by the helpers above, to copy the JSON of each from: signed webhook,
/// single-use token, scheduled job, encryption, request rules and composite keys. Valid, with no warning.
pub fn showcase() -> Project {
    let mut p = orders();
    add_single_use_token(&mut p);
    add_cleaner_job(&mut p);
    add_stripe_webhook(&mut p);
    add_raw_archive(&mut p);
    add_sealed_text(&mut p);
    add_signup(&mut p);
    add_field_rules(&mut p);
    add_challenge(&mut p);
    add_login(&mut p);
    add_jwt(&mut p);
    add_shipments(&mut p);
    add_totp(&mut p);
    add_passkeys(&mut p);
    add_avatars(&mut p);
    add_notes(&mut p);
    add_usage(&mut p);
    add_api_keys(&mut p);
    add_refresh_tokens(&mut p);
    add_cached_account(&mut p);
    add_search(&mut p);
    add_invoices(&mut p);
    add_calendar(&mut p);
    add_audit(&mut p);
    add_flags(&mut p);
    add_sql_reads(&mut p);
    add_nested_reads(&mut p);
    add_mailer(&mut p);
    add_mail_design(&mut p);
    add_live_events(&mut p);
    add_basket_lines(&mut p);
    add_csv_lines(&mut p);
    add_schema_changes(&mut p);
    add_receipts(&mut p);
    add_http_calls(&mut p);
    add_invoice_pdf(&mut p);
    // The JSON of the API goes out compressed to the clients that accept it.
    p.services[0].compression = true;
    add_fragments(&mut p);
    add_workbook(&mut p);
    p
}

/// Adds to the first service the import of a rota kept in a spreadsheet: an `.xlsx` sent in base64, whose first visible
/// sheet is a crosstab (the posts down the first column, a line of days above a line of hours, a name where they cross).
/// Each filled cell becomes one item that says where it was read; a cell that cannot be read does not refuse the file,
/// it is answered with the others. The step only opens the file: who the names are is the business of the flow.
pub fn add_workbook(p: &mut Project) {
    let string = || FieldType::String;
    p.messages
        .push(api("RotaUpload", vec![field("file", string())]));
    p.messages.push(api(
        "RotaCell",
        vec![
            field("cell", string()),
            field("post", string()),
            field("day", string()),
            field("hours", string()),
            field("name", string()),
        ],
    ));
    p.messages.push(api(
        "RotaRefusedCell",
        vec![
            field("sheet", string()),
            field("cell", string()),
            field("message", string()),
        ],
    ));
    let list = |name: &str, message: &str| {
        let mut f = msg_field(name, message);
        f.repeated = true;
        f
    };
    p.messages.push(api(
        "RotaRead",
        vec![
            list("cells", "RotaCell"),
            list("refused", "RotaRefusedCell"),
        ],
    ));
    let from = |field: &str, from, index| XlsxField {
        field: field.into(),
        from,
        index,
        name: None,
    };
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "read_rota".into(),
        method: HttpMethod::Post,
        path: "/rota/read".into(),
        request: "RotaUpload".into(),
        response: "RotaRead".into(),
        status: 200,
        steps: vec![
            Step::XlsxRead {
                id: "x1".into(),
                input: path("input.file"),
                max_bytes: 2 * 1024 * 1024,
                sheet: None,
                layout: XlsxLayout::Crosstab,
                header_row: None,
                header_rows: Some(lit(2)),
                label_column: None,
                label_columns: None,
                schema: "RotaCell".into(),
                fields: vec![
                    from("cell", XlsxSource::Cell, None),
                    from("post", XlsxSource::Label, None),
                    from("day", XlsxSource::Header, Some(1)),
                    from("hours", XlsxSource::Header, Some(2)),
                    from("name", XlsxSource::Value, None),
                ],
                mode: CsvMode::Partial,
                bind: "cells".into(),
                rejected_schema: Some("RotaRefusedCell".into()),
                rejected_bind: Some("refused".into()),
                max_cells: XLSX_DEFAULT_CELLS,
                max_unzipped_bytes: XLSX_DEFAULT_UNZIPPED_BYTES,
                max_concurrent: None,
                concurrency_group: None,
                metric: None,
            },
            Step::Respond {
                id: "x2".into(),
                fields: vec![set("cells", path("cells")), set("refused", path("refused"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// The journal of changes of the first service's tables, as a project that lived a while keeps it: `orders.amount` was
/// called `total` and was an `int32` (renamed, then widened), `orders` had a `legacy_flag` column and the service had a
/// table `order_drafts`, both dropped. A database migrated before any of this keeps its rows through all four.
pub fn add_schema_changes(p: &mut Project) {
    let svc = &mut p.services[0];
    if let Some(orders) = svc.tables.iter_mut().find(|t| t.name == "orders")
        && let Some(amount) = orders.columns.iter_mut().find(|c| c.name == "amount")
    {
        amount.renamed_from = vec!["total".into()];
        amount.retyped_from = Some(ColumnType::Int32);
        orders.dropped_columns.push("legacy_flag".into());
    }
    svc.dropped_tables.push("order_drafts".into());
}

/// Adds to the first service a login: a rate limit per e-mail, the stored hash read with a query of its own (absent
/// for an unknown account, which is checked all the same against a dummy hash), the same `401` whichever of the
/// e-mail or the password is wrong, then a random token and its hash, and the session cookie.
pub fn add_login(p: &mut Project) {
    let string = || FieldType::String;
    let mut email = field("email", string());
    email.rules = vec![Rule::Email];
    p.messages.push(api(
        "LoginBody",
        vec![email, {
            let mut f = field("password", string());
            f.rules = vec![Rule::Length { min: 1, max: 128 }];
            f
        }],
    ));
    p.messages.push(api(
        "LoginAck",
        vec![field("email", string()), field("access_token", string())],
    ));
    p.messages
        .push(api("AccountHash", vec![field("password_hash", string())]));
    let mut found = sql_read("g11", SqlOp::Select, "accounts", "found");
    if let Step::Sql {
        columns,
        many,
        into,
        conditions,
        limit,
        ..
    } = &mut found
    {
        *columns = vec!["password_hash".into()];
        *many = true;
        *into = Some("AccountHash".into());
        *limit = Some(1);
        *conditions = vec![SqlCondition {
            or: Vec::new(),
            ignore_accents: false,
            optional: false,
            column: "email".into(),
            op: CmpOp::Eq,
            value: path("input.email"),
            test: Default::default(),
        }];
    }
    let mut password_hash = Column::new("password_hash", ColumnType::String);
    password_hash.nullable = false;
    let mut email_column = Column::new("email", ColumnType::String);
    email_column.primary_key = true;
    p.services[0]
        .tables
        .push(Table::new("accounts", vec![email_column, password_hash]));
    let mut session = Cookie::new("session", path("session_token"));
    session.max_age_secs = Some(900);
    // The same access token the body carries, for the browser that would rather not keep it in a script.
    let mut access = Cookie::new("access_token", path("access_token"));
    access.max_age_secs = Some(300);
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "login".into(),
        method: HttpMethod::Post,
        path: "/login".into(),
        request: "LoginBody".into(),
        response: "LoginAck".into(),
        status: 200,
        steps: vec![
            // The attempts are counted for all the replicas: a guesser must not get five tries per instance.
            Step::RateLimit {
                code: None,
                message: None,
                id: "g1".into(),
                key: path("input.email"),
                max: 5,
                window_secs: 900,
                shared: true,
                metric: None,
            },
            // None for an unknown account: the check below then runs against a dummy hash. Read by an `sql` step, not by Rust
            // that the generator cannot read: it then knows that nothing is written, and holds no connection during the check.
            Step::Let {
                id: "g2".into(),
                name: "stored".into(),
                value_type: FieldType::String,
                optional: true,
                repeated: false,
                mutable: true,
                value: lit(Value::Null),
                metric: None,
            },
            found,
            Step::ForEach {
                id: "g12".into(),
                item: "account".into(),
                list: path("found"),
                steps: vec![Step::Assign {
                    id: "g13".into(),
                    name: "stored".into(),
                    value: path("account.password_hash"),
                    metric: None,
                }],
                metric: None,
            },
            Step::VerifyPassword {
                id: "g3".into(),
                password: path("input.password"),
                stored: path("stored"),
                bind: "password_ok".into(),
                weakness: None,
                on_fail: None,
                concurrency_group: None,
                max_concurrent: None,
                metric: None,
            },
            // The same answer whether the e-mail or the password was wrong.
            Step::Branch {
                id: "g4".into(),
                condition: Condition::Compare {
                    left: path("password_ok"),
                    op: CmpOp::Eq,
                    right: lit(false),
                },
                then: vec![Step::Fail {
                    id: "g5".into(),
                    status: 401,
                    message: "invalid credentials".into(),
                    code: None,
                    params: vec![],
                    retry_after: None,
                    publish: None,
                    metric: None,
                }],
                otherwise: vec![],
                metric: None,
            },
            Step::RandomToken {
                id: "g6".into(),
                bind: "session_token".into(),
                metric: None,
            },
            // What a session table would store: the hash of the token, never the token.
            Step::Sha256 {
                id: "g7".into(),
                input: path("session_token"),
                bind: "session_hash".into(),
                metric: None,
            },
            Step::Code {
                id: "g8".into(),
                code: "tracing::info!(session = %session_hash, \"login\");".into(),
                metric: None,
            },
            // A short access token, verifiable by anyone who has the published public key.
            Step::SignJwt {
                id: "g10".into(),
                key_env: "JWT_SIGNING_KEY".into(),
                issuer: "orders".into(),
                ttl_secs: 300,
                claims: vec![
                    set("sub", path("input.email")),
                    set("roles", lit(serde_json::json!(["member"]))),
                    set("tid", lit("acme")),
                ],
                bind: "access_token".into(),
                metric: None,
            },
            Step::Respond {
                id: "g9".into(),
                fields: vec![
                    set("email", path("input.email")),
                    set("access_token", path("access_token")),
                ],
                status: None,
                cookies: vec![session, access],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Adds to the first service what an access token needs besides the login that issues it: the route that checks
/// one (`GET /whoami` with `Authorization: Bearer`, `GET /session` with the `access_token` cookie, the claims read
/// as the schema `AccessClaims`) and the public route that publishes the key (`GET /.well-known/jwks.json`), which
/// the services that verify on their own fetch.
pub fn add_jwt(p: &mut Project) {
    let string = || FieldType::String;
    let mut roles = field("roles", string());
    roles.repeated = true;
    // `tid` is the tenant of the account: empty when the token has none, which a flow that uses it must refuse.
    p.messages.push(api(
        "AccessClaims",
        vec![
            field("sub", string()),
            roles.clone(),
            field("tid", string()),
        ],
    ));
    // The token comes from the `Authorization` header, or from the session cookie `login` sets.
    let from = |source: RequestSource| {
        let mut token = field("token", string());
        token.lenient = true; // the flow answers 401 itself
        token.source = Some(source);
        token
    };
    p.messages.push(api(
        "WhoamiRequest",
        vec![from(RequestSource::Header {
            name: "Authorization".into(),
        })],
    ));
    p.messages.push(api(
        "SessionRequest",
        vec![from(RequestSource::Cookie {
            name: "access_token".into(),
        })],
    ));
    p.messages
        .push(api("WhoamiView", vec![field("sub", string()), roles]));
    // The shape of a JWKS (RFC 7517), which the `jwks` step fills.
    p.messages.push(api(
        "Jwk",
        vec![
            field("kty", string()),
            field("crv", string()),
            field("alg", string()),
            field("kid", string()),
            field("x", string()),
        ],
    ));
    let mut keys = msg_field("keys", "Jwk");
    keys.repeated = true;
    p.messages.push(api("Jwks", vec![keys]));
    p.messages.push(api("JwksRequest", vec![]));
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "whoami".into(),
        method: HttpMethod::Get,
        path: "/whoami".into(),
        request: "WhoamiRequest".into(),
        response: "WhoamiView".into(),
        status: 200,
        steps: vec![
            // The same 401 whatever is wrong with the token.
            Step::VerifyJwt {
                id: "k1".into(),
                token: path("input.token"),
                bearer: true,
                source: JwksSource::Keys {
                    key_envs: vec!["JWT_SIGNING_KEY".into()],
                },
                issuer: "orders".into(),
                schema: "AccessClaims".into(),
                bind: "claims".into(),
                other_issuer: None,
                metric: None,
            },
            Step::Respond {
                id: "k2".into(),
                fields: vec![
                    set("sub", path("claims.sub")),
                    set("roles", path("claims.roles")),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "jwks".into(),
        method: HttpMethod::Get,
        path: "/.well-known/jwks.json".into(),
        request: "JwksRequest".into(),
        response: "Jwks".into(),
        status: 200,
        steps: vec![
            Step::Jwks {
                id: "k3".into(),
                key_envs: vec!["JWT_SIGNING_KEY".into()],
                bind: "published".into(),
                metric: None,
            },
            Step::Respond {
                id: "k4".into(),
                fields: vec![set("keys", path("published.keys"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
    // The same check, for a browser that keeps the token in a cookie.
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "session".into(),
        method: HttpMethod::Get,
        path: "/session".into(),
        request: "SessionRequest".into(),
        response: "WhoamiView".into(),
        status: 200,
        steps: vec![
            Step::VerifyJwt {
                id: "k5".into(),
                token: path("input.token"),
                bearer: false,
                source: JwksSource::Keys {
                    key_envs: vec!["JWT_SIGNING_KEY".into()],
                },
                issuer: "orders".into(),
                schema: "AccessClaims".into(),
                bind: "claims".into(),
                other_issuer: None,
                metric: None,
            },
            Step::Respond {
                id: "k6".into(),
                fields: vec![
                    set("sub", path("claims.sub")),
                    set("roles", path("claims.roles")),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Adds to the first service a second factor: enrolling an authenticator app (the sealed secret is stored, the `otpauth://`
/// URI and the recovery codes are shown once), checking a code (after a rate limit, the same `401` whatever is wrong), and
/// spending a recovery code when the phone is lost.
pub fn add_totp(p: &mut Project) {
    let string = || FieldType::String;
    let mut codes = field("recovery_codes", string());
    codes.repeated = true;
    p.messages.push(api(
        "TotpSetup",
        vec![
            field("sealed", string()),
            field("otpauth_url", string()),
            field("secret", string()),
        ],
    ));
    p.messages
        .push(api("EnrolBody", vec![field("account", string())]));
    p.messages.push(api(
        "EnrolView",
        vec![
            field("otpauth_url", string()),
            field("secret", string()),
            codes,
        ],
    ));
    p.messages.push(api(
        "CodeBody",
        vec![field("account", string()), field("code", string())],
    ));
    p.messages
        .push(api("CodeAck", vec![field("ok", FieldType::Bool)]));

    let mut account = Column::new("account", ColumnType::String);
    account.primary_key = true;
    p.services[0].tables.push(Table::new(
        "two_factor",
        vec![account, Column::new("secret_sealed", ColumnType::String)],
    ));
    let sql = |id: &str, op: SqlOp, columns: &[&str], values: Vec<Assignment>, missing| Step::Sql {
        found_bind: None,
        lock: None,
        id: id.into(),
        op,
        table: "two_factor".into(),
        bind: (op == SqlOp::Select).then(|| "factor".to_string()),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        many: false,
        into: None,
        conditions: if op == SqlOp::Select {
            vec![SqlCondition {
                or: Vec::new(),
                ignore_accents: false,
                optional: false,
                column: "account".into(),
                op: CmpOp::Eq,
                value: path("input.account"),
                test: Default::default(),
            }]
        } else {
            vec![]
        },
        values,
        order_by: None,
        descending: false,
        limit: None,
        missing,
        joins: vec![],
        column_as: Default::default(),
        then_by: vec![],
        order_from: None,
        limit_from: None,
        offset: None,
        cursor: vec![],
        total_bind: None,
        filter: None,
        more_bind: None,
        last_bind: None,
        conflict: vec![],
        computed: vec![],
        aggregates: vec![],
        children: vec![],
        group_by: vec![],
        measures: vec![],
        dictionary: false,
        on_conflict: vec![],
        metric: None,
    };
    let ack = |id: &str| Step::Respond {
        id: id.into(),
        fields: vec![set("ok", lit(true))],
        status: None,
        cookies: vec![],
        headers: vec![],
        metric: None,
    };
    let route = |name: &str, path: &str, request: &str, response: &str, steps| Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: name.into(),
        method: HttpMethod::Post,
        path: path.into(),
        request: request.into(),
        response: response.into(),
        status: 200,
        steps,
    };
    p.services[0].routes.push(route(
        "enrol_totp",
        "/2fa/enrol",
        "EnrolBody",
        "EnrolView",
        vec![
            Step::TotpGenerate {
                id: "f1".into(),
                key_env: "TOTP_ENCRYPTION_KEY".into(),
                issuer: "Orders".into(),
                account: path("input.account"),
                bind: "setup".into(),
                metric: None,
            },
            // Only the sealed secret is kept: the URI and the base32 text are shown once.
            sql(
                "f2",
                SqlOp::Insert,
                &[],
                vec![
                    set("account", path("input.account")),
                    set("secret_sealed", path("setup.sealed")),
                ],
                None,
            ),
            Step::RecoveryCodes {
                id: "f3".into(),
                account: path("input.account"),
                count: 8,
                bind: "codes".into(),
                metric: None,
            },
            Step::Respond {
                id: "f4".into(),
                fields: vec![
                    set("otpauth_url", path("setup.otpauth_url")),
                    set("secret", path("setup.secret")),
                    set("recovery_codes", path("codes")),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    ));
    let refused = || {
        Some(SqlMissing {
            status: 401,
            message: "invalid code".into(),
            code: None,
            params: vec![],
        })
    };
    p.services[0].routes.push(route(
        "verify_totp",
        "/2fa/verify",
        "CodeBody",
        "CodeAck",
        vec![
            // Five tries by account every 15 minutes, before the code is looked at.
            Step::RateLimit {
                code: None,
                message: None,
                id: "f5".into(),
                key: path("input.account"),
                max: 5,
                window_secs: 900,
                shared: false,
                metric: None,
            },
            // An account that never enrolled gets the answer of a wrong code.
            sql("f6", SqlOp::Select, &["secret_sealed"], vec![], refused()),
            Step::TotpVerify {
                id: "f7".into(),
                key_env: "TOTP_ENCRYPTION_KEY".into(),
                sealed: path("factor.secret_sealed"),
                code: path("input.code"),
                account: path("input.account"),
                on_fail: audit_on_fail("CODE_REFUSE"),
                metric: None,
            },
            ack("f8"),
        ],
    ));
    p.services[0].routes.push(route(
        "recover_totp",
        "/2fa/recover",
        "CodeBody",
        "CodeAck",
        vec![
            Step::RateLimit {
                code: None,
                message: None,
                id: "f9".into(),
                key: path("input.account"),
                max: 5,
                window_secs: 900,
                shared: false,
                metric: None,
            },
            Step::RecoveryCodeUse {
                id: "f10".into(),
                account: path("input.account"),
                code: path("input.code"),
                on_fail: audit_on_fail("CODE_REFUSE"),
                metric: None,
            },
            ack("f11"),
        ],
    ));
}

/// Adds to the first service the four requests of passkeys: registering a device (the account is the one of the verified
/// access token, read from the `Authorization` header) and logging in with it, which gives the access token. It needs
/// [`add_jwt`], whose `AccessClaims` and signing key it uses.
pub fn add_passkeys(p: &mut Project) {
    let string = || FieldType::String;
    let bearer = || {
        let mut token = field("token", string());
        token.lenient = true; // the flow answers 401 itself
        token.source = Some(RequestSource::Header {
            name: "Authorization".into(),
        });
        token
    };
    p.messages.push(api(
        "PasskeyChallenge",
        vec![field("state_id", string()), field("options", string())],
    ));
    p.messages
        .push(api("PasskeyEnrol", vec![bearer(), field("name", string())]));
    p.messages.push(api(
        "PasskeyEnrolAnswer",
        vec![
            bearer(),
            field("state_id", string()),
            field("credential", string()),
        ],
    ));
    p.messages
        .push(api("PasskeyAck", vec![field("ok", FieldType::Bool)]));
    p.messages
        .push(api("PasskeyLoginBody", vec![field("account", string())]));
    // A login that names nobody has no account to count the attempts under: the caller is counted instead.
    let mut client = field("client", string());
    client.lenient = true;
    client.source = Some(RequestSource::Header {
        name: "X-Forwarded-For".into(),
    });
    p.messages.push(api("PasskeyDiscoverBody", vec![client]));
    p.messages.push(api(
        "PasskeyLoginAnswer",
        vec![field("state_id", string()), field("credential", string())],
    ));
    p.messages
        .push(api("PasskeySession", vec![field("access_token", string())]));

    let who = |id: &str| Step::VerifyJwt {
        id: id.into(),
        token: path("input.token"),
        bearer: true,
        source: JwksSource::Keys {
            key_envs: vec!["JWT_SIGNING_KEY".into()],
        },
        issuer: "orders".into(),
        schema: "AccessClaims".into(),
        bind: "claims".into(),
        other_issuer: None,
        metric: None,
    };
    let route = |name: &str, route: &str, request: &str, response: &str, steps| Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: name.into(),
        method: HttpMethod::Post,
        path: route.into(),
        request: request.into(),
        response: response.into(),
        status: 200,
        steps,
    };
    let challenge_back = |id: &str| Step::Respond {
        id: id.into(),
        fields: vec![
            set("state_id", path("challenge.state_id")),
            set("options", path("challenge.options")),
        ],
        status: None,
        cookies: vec![],
        headers: vec![],
        metric: None,
    };
    let routes = &mut p.services[0].routes;
    routes.push(route(
        "passkey_register_start",
        "/passkeys/register/start",
        "PasskeyEnrol",
        "PasskeyChallenge",
        vec![
            who("p1"),
            Step::PasskeyRegisterStart {
                id: "p2".into(),
                account: path("claims.sub"),
                name: path("input.name"),
                app_url: None,
                bind: "challenge".into(),
                metric: None,
            },
            challenge_back("p3"),
        ],
    ));
    routes.push(route(
        "passkey_register_finish",
        "/passkeys/register/finish",
        "PasskeyEnrolAnswer",
        "PasskeyAck",
        vec![
            who("p4"),
            Step::PasskeyRegisterFinish {
                id: "p5".into(),
                state_id: path("input.state_id"),
                credential: path("input.credential"),
                account: path("claims.sub"),
                app_url: None,
                metric: None,
            },
            Step::Respond {
                id: "p6".into(),
                fields: vec![set("ok", lit(true))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    ));
    routes.push(route(
        "passkey_login_start",
        "/passkeys/login/start",
        "PasskeyLoginBody",
        "PasskeyChallenge",
        vec![
            // An account without a passkey is refused: that tells it has none, so the attempts are counted.
            Step::RateLimit {
                code: None,
                message: None,
                id: "p7".into(),
                key: path("input.account"),
                max: 10,
                window_secs: 900,
                shared: false,
                metric: None,
            },
            Step::PasskeyLoginStart {
                id: "p8".into(),
                account: Some(path("input.account")),
                app_url: None,
                bind: "challenge".into(),
                metric: None,
            },
            challenge_back("p9"),
        ],
    ));
    routes.push(route(
        "passkey_login_finish",
        "/passkeys/login/finish",
        "PasskeyLoginAnswer",
        "PasskeySession",
        vec![
            Step::PasskeyLoginFinish {
                id: "p10".into(),
                state_id: path("input.state_id"),
                credential: path("input.credential"),
                app_url: None,
                bind: "account".into(),
                on_fail: audit_on_fail("PASSKEY_REFUSEE"),
                metric: None,
            },
            Step::SignJwt {
                id: "p11".into(),
                key_env: "JWT_SIGNING_KEY".into(),
                issuer: "orders".into(),
                ttl_secs: 300,
                claims: vec![
                    set("sub", path("account")),
                    set("roles", lit(serde_json::json!(["member"]))),
                ],
                bind: "access_token".into(),
                metric: None,
            },
            Step::Respond {
                id: "p12".into(),
                fields: vec![set("access_token", path("access_token"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    ));
    // The discoverable login: no account in the request. Its second request is `passkey_login_finish`.
    routes.push(route(
        "passkey_discover_start",
        "/passkeys/discover/start",
        "PasskeyDiscoverBody",
        "PasskeyChallenge",
        vec![
            Step::RateLimit {
                code: None,
                message: None,
                id: "p13".into(),
                key: path("input.client"),
                max: 30,
                window_secs: 900,
                shared: false,
                metric: None,
            },
            Step::PasskeyLoginStart {
                id: "p14".into(),
                account: None,
                app_url: None,
                bind: "challenge".into(),
                metric: None,
            },
            challenge_back("p15"),
        ],
    ));
}

/// Adds to the first service the profile picture of an account, in a private bucket: sent as base64 in a JSON request,
/// recognised by its first bytes (PNG or JPEG, 2 MiB at most, never SVG), stored under the id of the verified account,
/// read back and deleted. It needs [`add_jwt`], whose `AccessClaims` and signing key it uses.
pub fn add_avatars(p: &mut Project) {
    let string = || FieldType::String;
    let bearer = || {
        let mut token = field("token", string());
        token.lenient = true; // the flow answers 401 itself
        token.source = Some(RequestSource::Header {
            name: "Authorization".into(),
        });
        token
    };
    let mut image = field("image", string());
    image.optional = true;
    p.messages.push(api(
        "AvatarUpload",
        vec![bearer(), field("image", string())],
    ));
    p.messages.push(api("AvatarRequest", vec![bearer()]));
    p.messages.push(api("AvatarView", vec![image]));
    p.messages
        .push(api("AvatarAck", vec![field("content_type", string())]));
    p.messages
        .push(api("AvatarDone", vec![field("ok", FieldType::Bool)]));
    // The direct way: the service only signs, the client talks to the store (or its CDN).
    p.messages.push(api(
        "AvatarSign",
        vec![
            bearer(),
            field("content_type", string()),
            field("size", FieldType::Int64),
        ],
    ));
    p.messages
        .push(api("AvatarUrl", vec![field("url", string())]));

    let who = |id: &str| Step::VerifyJwt {
        id: id.into(),
        token: path("input.token"),
        bearer: true,
        source: JwksSource::Keys {
            key_envs: vec!["JWT_SIGNING_KEY".into()],
        },
        issuer: "orders".into(),
        schema: "AccessClaims".into(),
        bind: "claims".into(),
        other_issuer: None,
        metric: None,
    };
    let route = |name: &str, method, request: &str, response: &str, steps| Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: name.into(),
        method,
        path: "/avatar".into(),
        request: request.into(),
        response: response.into(),
        status: 200,
        steps,
    };
    let routes = &mut p.services[0].routes;
    routes.push(route(
        "put_avatar",
        HttpMethod::Put,
        "AvatarUpload",
        "AvatarAck",
        vec![
            who("v1"),
            // The type comes from the bytes, never from what the client says.
            Step::ImageSniff {
                id: "v2".into(),
                input: path("input.image"),
                allow: vec![ImageKind::Png, ImageKind::Jpeg],
                max_bytes: 2 * 1024 * 1024,
                bind: "content_type".into(),
                metric: None,
            },
            Step::ObjectPut {
                id: "v3".into(),
                bucket_env: "AVATAR_BUCKET".into(),
                key: path("claims.sub"),
                body: path("input.image"),
                content_type: path("content_type"),
                concurrency_group: None,
                max_concurrent: None,
                metric: None,
            },
            Step::Respond {
                id: "v4".into(),
                fields: vec![set("content_type", path("content_type"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    ));
    routes.push(route(
        "get_avatar",
        HttpMethod::Get,
        "AvatarRequest",
        "AvatarView",
        vec![
            who("v5"),
            Step::ObjectGet {
                id: "v6".into(),
                bucket_env: "AVATAR_BUCKET".into(),
                key: path("claims.sub"),
                bind: "avatar".into(),
                concurrency_group: None,
                max_concurrent: None,
                metric: None,
            },
            Step::Respond {
                id: "v7".into(),
                fields: vec![set("image", path("avatar"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    ));
    routes.push(route(
        "delete_avatar",
        HttpMethod::Delete,
        "AvatarRequest",
        "AvatarDone",
        vec![
            who("v8"),
            Step::ObjectDelete {
                id: "v9".into(),
                bucket_env: "AVATAR_BUCKET".into(),
                key: path("claims.sub"),
                metric: None,
            },
            Step::Respond {
                id: "v10".into(),
                fields: vec![set("ok", lit(true))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    ));
    // Direct to the store: a signed URL to upload the avatar, and one to read it, so that no byte crosses the service.
    let mut upload = route(
        "sign_avatar_upload",
        HttpMethod::Post,
        "AvatarSign",
        "AvatarUrl",
        vec![
            who("v11"),
            Step::ObjectPresignPut {
                id: "v12".into(),
                bucket_env: "AVATAR_BUCKET".into(),
                key: path("claims.sub"),
                content_type: path("input.content_type"),
                size: path("input.size"),
                max_bytes: 2 * 1024 * 1024,
                expires_secs: 300,
                bind: "url".into(),
                metric: None,
            },
            Step::Respond {
                id: "v13".into(),
                fields: vec![set("url", path("url"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    );
    upload.path = "/avatar/upload-url".into();
    routes.push(upload);
    let mut download = route(
        "sign_avatar_download",
        HttpMethod::Get,
        "AvatarRequest",
        "AvatarUrl",
        vec![
            who("v14"),
            Step::ObjectPresignGet {
                id: "v15".into(),
                bucket_env: "AVATAR_BUCKET".into(),
                key: path("claims.sub"),
                expires_secs: 300,
                bind: "url".into(),
                metric: None,
            },
            Step::Respond {
                id: "v16".into(),
                fields: vec![set("url", path("url"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    );
    download.path = "/avatar/url".into();
    routes.push(download);
}

/// Refresh tokens that work once: a login starts a family, each refresh spends the token and issues the next one, and a token
/// presented again revokes its family (answered with its own status and code).
pub fn add_refresh_tokens(p: &mut Project) {
    let string = || FieldType::String;
    p.messages
        .push(api("RefreshStart", vec![field("account", string())]));
    p.messages
        .push(api("RefreshBody", vec![field("refresh_token", string())]));
    p.messages.push(api(
        "RefreshIssued",
        vec![field("refresh_token", string()), field("account", string())],
    ));
    p.messages
        .push(api("LoggedOut", vec![field("done", FieldType::Bool)]));
    let routes = &mut p.services[0].routes;
    let route = |name: &str, url: &str, request: &str, who: &str, step: Step| Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: name.into(),
        method: HttpMethod::Post,
        path: url.into(),
        request: request.into(),
        response: "RefreshIssued".into(),
        status: 200,
        steps: vec![
            step,
            Step::Respond {
                id: "r2".into(),
                fields: vec![
                    set("refresh_token", path("refresh")),
                    set("account", path(who)),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    };
    routes.push(route(
        "start_refresh",
        "/auth/refresh/start",
        "RefreshStart",
        "input.account",
        Step::RefreshRotate {
            id: "r1".into(),
            token: None,
            subject: Some(path("input.account")),
            ttl_secs: 2_592_000,
            bind: "refresh".into(),
            subject_bind: None,
            on_replay: None,
            metric: None,
        },
    ));
    routes.push(route(
        "rotate_refresh",
        "/auth/refresh",
        "RefreshBody",
        "who",
        Step::RefreshRotate {
            id: "r1".into(),
            token: Some(path("input.refresh_token")),
            subject: None,
            ttl_secs: 2_592_000,
            bind: "refresh".into(),
            subject_bind: Some("who".into()),
            on_replay: Some(OnFail {
                publish: None,
                fail: Some(FailAs {
                    status: 401,
                    message: "session compromised, sign in again".into(),
                    code: Some("SESSION_COMPROMISE".into()),
                }),
            }),
            metric: None,
        },
    ));
    // The logout: the family of the presented token ends, whatever the token is.
    routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "logout".into(),
        method: HttpMethod::Post,
        path: "/auth/logout".into(),
        request: "RefreshBody".into(),
        response: "LoggedOut".into(),
        status: 200,
        steps: vec![
            Step::RefreshRevoke {
                id: "l1".into(),
                token: path("input.refresh_token"),
                subject: None,
                metric: None,
            },
            Step::Respond {
                id: "l2".into(),
                fields: vec![set("done", lit(true))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// A catalogue people search by words (Meilisearch): `PUT /catalog` keeps a product in the index `products` (or takes it out
/// when it has no price any more), `GET /catalog/search` finds the products of one shop that match what was typed, the
/// cheapest first, with how many match in all. The index is declared once on the service: its schema, the field that
/// identifies a document, and the fields a search can filter on and sort by.
pub fn add_search(p: &mut Project) {
    let string = || FieldType::String;
    p.messages.push(api(
        "ProductDoc",
        vec![
            field("id", string()),
            field("shop", string()),
            field("name", string()),
            field("description", string()),
            field("price", FieldType::Int64),
        ],
    ));
    p.messages.push(api(
        "ProductSearch",
        vec![field("q", string()), field("shop", string())],
    ));
    let mut items = msg_field("items", "ProductDoc");
    items.repeated = true;
    p.messages.push(api(
        "ProductHits",
        vec![items, field("total", FieldType::Int64)],
    ));
    p.services[0].search_indexes.push(SearchIndex {
        name: "products".into(),
        schema: "ProductDoc".into(),
        key: "id".into(),
        searchable: vec!["name".into(), "description".into()],
        filterable: vec!["shop".into()],
        sortable: vec!["price".into()],
    });
    let routes: Vec<Route> = serde_json::from_value(serde_json::json!([
        {
            "name": "keep_product", "method": "put", "path": "/catalog",
            "request": "ProductDoc", "response": "ProductDoc", "status": 200,
            "steps": [
                { "type": "branch", "id": "se1",
                  "condition": { "kind": "compare", "left": { "kind": "path", "path": "input.price" }, "op": "eq",
                                 "right": { "kind": "literal", "value": 0 } },
                  "then": [
                      { "type": "searchDelete", "id": "se2", "index": "products",
                        "document": { "kind": "path", "path": "input.id" } } ],
                  "otherwise": [
                      { "type": "searchPut", "id": "se3", "index": "products",
                        "value": { "kind": "path", "path": "input" } } ] },
                { "type": "respond", "id": "se4", "fields": [
                    { "field": "id", "value": { "kind": "path", "path": "input.id" } },
                    { "field": "shop", "value": { "kind": "path", "path": "input.shop" } },
                    { "field": "name", "value": { "kind": "path", "path": "input.name" } },
                    { "field": "description", "value": { "kind": "path", "path": "input.description" } },
                    { "field": "price", "value": { "kind": "path", "path": "input.price" } } ] }
            ]
        },
        {
            "name": "search_products", "method": "get", "path": "/catalog/search",
            "request": "ProductSearch", "response": "ProductHits", "status": 200,
            "steps": [
                { "type": "searchQuery", "id": "se5", "index": "products",
                  "query": { "kind": "path", "path": "input.q" },
                  "filters": [{ "field": "shop", "value": { "kind": "path", "path": "input.shop" } }],
                  "sort": "price", "limit": { "kind": "literal", "value": 20 },
                  "bind": "found", "totalBind": "total" },
                { "type": "respond", "id": "se6", "fields": [
                    { "field": "items", "value": { "kind": "path", "path": "found" } },
                    { "field": "total", "value": { "kind": "path", "path": "total" } } ] }
            ]
        }
    ]))
    .expect("the routes of the catalogue");
    p.services[0].routes.extend(routes);
}

/// The account of the caller, kept in the cache so that `GET /me` does not query the database each time: a hit answers from
/// the cache, a miss reads the row and keeps it for five minutes. `PATCH /me` changes the name in the database, then only that
/// field of the cached object; `DELETE /me` purges it, and the next read fills it again. Needs [`add_jwt`].
pub fn add_cached_account(p: &mut Project) {
    let string = || FieldType::String;
    let bearer = || {
        let mut token = field("token", string());
        token.lenient = true; // the flow answers 401 itself
        token.source = Some(RequestSource::Header {
            name: "Authorization".into(),
        });
        token
    };
    p.messages.push(api("MeRequest", vec![bearer()]));
    p.messages.push(api(
        "MePatch",
        vec![bearer(), field("display_name", string())],
    ));
    p.messages.push(api(
        "MeView",
        vec![
            field("account_id", string()),
            field("display_name", string()),
            field("locale", string()),
        ],
    ));
    let mut account_id = Column::new("account_id", ColumnType::String);
    account_id.primary_key = true;
    p.services[0].tables.push(Table::new(
        "profiles",
        vec![
            account_id,
            Column::new("display_name", ColumnType::String),
            Column::new("locale", ColumnType::String),
        ],
    ));
    let verify = |id: &str| Step::VerifyJwt {
        id: id.into(),
        token: path("input.token"),
        bearer: true,
        source: JwksSource::Keys {
            key_envs: vec!["JWT_SIGNING_KEY".into()],
        },
        issuer: "orders".into(),
        schema: "AccessClaims".into(),
        bind: "claims".into(),
        other_issuer: None,
        metric: None,
    };
    let key = || template("me:{claims.sub}");
    let mine = || SqlCondition {
        or: Vec::new(),
        ignore_accents: false,
        optional: false,
        column: "account_id".into(),
        op: CmpOp::Eq,
        value: path("claims.sub"),
        test: Default::default(),
    };
    let sql = |id: &str, op: SqlOp, bind: Option<&str>, values: Vec<Assignment>| Step::Sql {
        found_bind: None,
        lock: None,
        id: id.into(),
        op,
        table: "profiles".into(),
        bind: bind.map(Into::into),
        columns: if op == SqlOp::Select {
            vec!["account_id".into(), "display_name".into(), "locale".into()]
        } else {
            vec![]
        },
        many: false,
        into: (op == SqlOp::Select).then(|| "MeView".into()),
        conditions: vec![mine()],
        values,
        order_by: None,
        descending: false,
        limit: None,
        missing: None,
        joins: vec![],
        column_as: Default::default(),
        then_by: vec![],
        order_from: None,
        limit_from: None,
        offset: None,
        cursor: vec![],
        total_bind: None,
        filter: None,
        more_bind: None,
        last_bind: None,
        conflict: vec![],
        computed: vec![],
        aggregates: vec![],
        children: vec![],
        group_by: vec![],
        measures: vec![],
        dictionary: false,
        on_conflict: vec![],
        metric: None,
    };
    let answer = |id: &str, from: &str| Step::Respond {
        id: id.into(),
        fields: ["account_id", "display_name", "locale"]
            .into_iter()
            .map(|f| set(f, path(&format!("{from}.{f}"))))
            .collect(),
        status: None,
        cookies: vec![],
        headers: vec![],
        metric: None,
    };
    let route = |name: &str, method: HttpMethod, request: &str, steps: Vec<Step>| Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: name.into(),
        method,
        path: "/me".into(),
        request: request.into(),
        response: "MeView".into(),
        status: 200,
        steps,
    };
    let routes = &mut p.services[0].routes;
    routes.push(route(
        "read_me",
        HttpMethod::Get,
        "MeRequest",
        vec![
            verify("m1"),
            Step::CacheGet {
                id: "m2".into(),
                key: key(),
                schema: "MeView".into(),
                bind: "cached".into(),
                found_bind: "hit".into(),
                metric: None,
            },
            Step::Branch {
                id: "m3".into(),
                condition: Condition::Test { value: path("hit") },
                then: vec![answer("m4", "cached")],
                otherwise: vec![
                    sql("m5", SqlOp::Select, Some("me"), vec![]),
                    Step::CacheSet {
                        id: "m6".into(),
                        key: key(),
                        schema: "MeView".into(),
                        value: path("me"),
                        ttl_ms: 300_000,
                        metric: None,
                    },
                    answer("m7", "me"),
                ],
                metric: None,
            },
        ],
    ));
    routes.push(route(
        "rename_me",
        HttpMethod::Patch,
        "MePatch",
        vec![
            verify("m8"),
            sql(
                "m9",
                SqlOp::Update,
                None,
                vec![set("display_name", path("input.display_name"))],
            ),
            // Only the name changed: the cached object keeps the rest, and its expiry.
            Step::CacheUpdate {
                id: "m10".into(),
                key: key(),
                schema: "MeView".into(),
                fields: vec![set("display_name", path("input.display_name"))],
                metric: None,
            },
            sql("m11", SqlOp::Select, Some("me"), vec![]),
            answer("m12", "me"),
        ],
    ));
    routes.push(route(
        "forget_me",
        HttpMethod::Delete,
        "MeRequest",
        vec![
            verify("m13"),
            sql("m14", SqlOp::Select, Some("me"), vec![]),
            sql("m15", SqlOp::Delete, None, vec![]),
            Step::CacheDelete {
                id: "m16".into(),
                key: key(),
                metric: None,
            },
            answer("m17", "me"),
        ],
    ));
}

/// API keys for a client that is a machine. A company, signed in with a token (the `tid` claim), issues keys scoped to what a
/// robot may do and revokes its own; the robot calls a route with `X-API-Key` and is answered for the company the key belongs to.
/// Needs [`add_jwt`], whose `AccessClaims` and signing key it uses.
pub fn add_api_keys(p: &mut Project) {
    let string = || FieldType::String;
    let header = |name: &str, header: &str| {
        let mut f = field(name, string());
        f.lenient = true; // the flow answers 401 itself
        f.source = Some(RequestSource::Header {
            name: header.into(),
        });
        f
    };
    p.messages.push(api(
        "ApiKeyIssue",
        vec![header("token", "Authorization"), field("name", string())],
    ));
    p.messages.push(api(
        "ApiKeyIssued",
        vec![field("key", string()), field("key_id", string())],
    ));
    p.messages.push(api(
        "ApiKeyRevocation",
        vec![header("token", "Authorization"), field("key_id", string())],
    ));
    p.messages.push(api(
        "ApiKeyRevoked",
        vec![field("revoked", FieldType::Bool)],
    ));
    p.messages
        .push(api("MachineCall", vec![header("api_key", "X-API-Key")]));
    p.messages
        .push(api("MachineAnswer", vec![field("owner", string())]));
    let verify_jwt = |id: &str| Step::VerifyJwt {
        id: id.into(),
        token: path("input.token"),
        bearer: true,
        source: JwksSource::Keys {
            key_envs: vec!["JWT_SIGNING_KEY".into()],
        },
        issuer: "orders".into(),
        schema: "AccessClaims".into(),
        bind: "claims".into(),
        other_issuer: None,
        metric: None,
    };
    let routes = &mut p.services[0].routes;
    routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "issue_api_key".into(),
        method: HttpMethod::Post,
        path: "/tenant/api-keys".into(),
        request: "ApiKeyIssue".into(),
        response: "ApiKeyIssued".into(),
        status: 201,
        steps: vec![
            verify_jwt("k1"),
            // The key is in the answer and nowhere else: only its hash is kept.
            Step::ApiKeyCreate {
                id: "k2".into(),
                owner: path("claims.tid"),
                name: path("input.name"),
                scopes: vec!["orders:read".into()],
                expires_in_secs: None,
                bind: "api_key".into(),
                key_id_bind: Some("api_key_id".into()),
                metric: None,
            },
            Step::Respond {
                id: "k3".into(),
                fields: vec![
                    set("key", path("api_key")),
                    set("key_id", path("api_key_id")),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
    routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "revoke_api_key".into(),
        method: HttpMethod::Delete,
        path: "/tenant/api-keys/{key_id}".into(),
        request: "ApiKeyRevocation".into(),
        response: "ApiKeyRevoked".into(),
        status: 200,
        steps: vec![
            verify_jwt("k4"),
            // A company revokes its own keys and no one else's.
            Step::ApiKeyRevoke {
                id: "k5".into(),
                key_id: path("input.key_id"),
                owner: Some(path("claims.tid")),
                metric: None,
            },
            Step::Respond {
                id: "k6".into(),
                fields: vec![set("revoked", lit(true))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
    routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "machine_orders".into(),
        method: HttpMethod::Get,
        path: "/machine/orders".into(),
        request: "MachineCall".into(),
        response: "MachineAnswer".into(),
        status: 200,
        steps: vec![
            Step::ApiKeyVerify {
                id: "k7".into(),
                key: path("input.api_key"),
                scope: Some("orders:read".into()),
                bind: "owner".into(),
                key_id_bind: None,
                metric: None,
            },
            Step::Respond {
                id: "k8".into(),
                fields: vec![set("owner", path("owner"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// A route that tells the calendar of a visitor from the time zone in its path: the day it is for them, when that day began (not a
/// multiple of 86 400 seconds: a day is 23 or 25 hours when the clocks change), the same time next week and next month on their
/// clock.
// (The variable is `instant`, not `now`: in the compact syntax of the editor `now` is the clock of the database.)
pub fn add_calendar(p: &mut Project) {
    p.messages.push(api(
        "CalendarRequest",
        vec![field("zone", FieldType::String)],
    ));
    p.messages.push(api(
        "CalendarAnswer",
        vec![
            field("today", FieldType::String),
            field("day_start", FieldType::Int64),
            field("next_week", FieldType::Int64),
            field("next_month", FieldType::Int64),
            field("paris_now", FieldType::String),
            field("written", FieldType::String),
        ],
    ));
    let zone = || path("input.zone");
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "calendar".into(),
        method: HttpMethod::Get,
        path: "/calendar/{zone}".into(),
        request: "CalendarRequest".into(),
        response: "CalendarAnswer".into(),
        status: 200,
        steps: vec![
            Step::Let {
                id: "t1".into(),
                name: "instant".into(),
                value_type: FieldType::Int64,
                optional: false,
                repeated: false,
                mutable: false,
                value: call(Func::NowSeconds, vec![]),
                metric: None,
            },
            Step::Respond {
                id: "t2".into(),
                fields: vec![
                    set(
                        "today",
                        call(Func::LocalDate, vec![path("instant"), zone()]),
                    ),
                    set(
                        "day_start",
                        call(Func::StartOfDay, vec![path("instant"), zone()]),
                    ),
                    set(
                        "next_week",
                        call(Func::AddDays, vec![path("instant"), lit(7), zone()]),
                    ),
                    set(
                        "next_month",
                        call(Func::AddMonths, vec![path("instant"), lit(1), zone()]),
                    ),
                    // A zone written in the flow is checked when the project is: a typo would be a 400 at every call.
                    set(
                        "paris_now",
                        call(Func::LocalTime, vec![path("instant"), lit("Europe/Paris")]),
                    ),
                    set(
                        "written",
                        call(
                            Func::FormatDateTime,
                            vec![path("instant"), zone(), lit("fr")],
                        ),
                    ),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// The audit journal: sending an invoice leaves a trace of who did it and what moved (`draft` to `sent`), written in the transaction of
/// the route, and a route reads the journal of the company, newest first, a page at a time. Needs [`add_jwt`], whose `AccessClaims`
/// and signing key it uses.
pub fn add_audit(p: &mut Project) {
    let string = || FieldType::String;
    let bearer = || {
        let mut token = field("token", string());
        token.lenient = true; // the flow answers 401 itself
        token.source = Some(RequestSource::Header {
            name: "Authorization".into(),
        });
        token
    };
    p.messages.push(api(
        "AuditEntry",
        vec![
            field("id", FieldType::Int64),
            field("at", string()),
            field("actor", string()),
            field("action", string()),
            field("target_type", string()),
            field("target_id", string()),
            field("before", string()),
            field("after", string()),
            {
                let mut changed = field("changed", string());
                changed.repeated = true;
                changed
            },
        ],
    ));
    p.messages.push(api(
        "InvoiceSend",
        vec![bearer(), field("invoice_id", string())],
    ));
    p.messages
        .push(api("InvoiceSent", vec![field("sent", FieldType::Bool)]));
    let mut cursor = field("cursor", FieldType::Int64);
    cursor.optional = true;
    p.messages.push(api("AuditQuery", vec![bearer(), cursor]));
    let mut entries = msg_field("entries", "AuditEntry");
    entries.repeated = true;
    let mut next = field("next_cursor", FieldType::Int64);
    next.optional = true;
    p.messages.push(api("AuditPage", vec![entries, next]));
    let verify_jwt = |id: &str| Step::VerifyJwt {
        id: id.into(),
        token: path("input.token"),
        bearer: true,
        source: JwksSource::Keys {
            key_envs: vec!["JWT_SIGNING_KEY".into()],
        },
        issuer: "orders".into(),
        schema: "AccessClaims".into(),
        bind: "claims".into(),
        other_issuer: None,
        metric: None,
    };
    let routes = &mut p.services[0].routes;
    routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "send_invoice".into(),
        method: HttpMethod::Post,
        path: "/tenant/invoices/{invoice_id}/send".into(),
        request: "InvoiceSend".into(),
        response: "InvoiceSent".into(),
        status: 200,
        steps: vec![
            verify_jwt("a1"),
            // The trace of the change, in the transaction of the change: both are kept, or neither.
            Step::Audit {
                id: "a2".into(),
                action: "invoice.sent".into(),
                target_type: "invoice".into(),
                target: path("input.invoice_id"),
                actor: path("claims.sub"),
                tenant: Some(path("claims.tid")),
                before: vec![set("status", lit("draft"))],
                after: vec![set("status", lit("sent"))],
                metric: None,
            },
            Step::Respond {
                id: "a3".into(),
                fields: vec![set("sent", lit(true))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
    routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "audit_journal".into(),
        method: HttpMethod::Get,
        path: "/tenant/audit".into(),
        request: "AuditQuery".into(),
        response: "AuditPage".into(),
        status: 200,
        steps: vec![
            verify_jwt("a4"),
            // A company reads its own entries, newest first; the cursor is the id of the last entry of the page before.
            Step::AuditRead {
                id: "a5".into(),
                tenant: path("claims.tid"),
                target_type: None,
                target: None,
                action: None,
                cursor: Some(call(
                    Func::Default,
                    vec![path("input.cursor"), lit(i64::MAX)],
                )),
                limit: DEFAULT_AUDIT_PAGE,
                bind: "entries".into(),
                next_cursor_bind: Some("next_cursor".into()),
                metric: None,
            },
            Step::Respond {
                id: "a6".into(),
                fields: vec![
                    set("entries", path("entries")),
                    set("next_cursor", path("next_cursor")),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// A feature flag: the new checkout is shipped dark and starts at a quarter of the accounts; an operator widens or narrows it with one
/// statement on `feature_flags`, with no deployment. The account is the subject (so it always gets the same answer), its company a
/// property a rule can look at. Needs [`add_jwt`], whose `AccessClaims` and signing key it uses.
pub fn add_flags(p: &mut Project) {
    let mut token = field("token", FieldType::String);
    token.lenient = true; // the flow answers 401 itself
    token.source = Some(RequestSource::Header {
        name: "Authorization".into(),
    });
    p.messages.push(api("FlagRequest", vec![token]));
    p.messages.push(api(
        "FlagAnswer",
        vec![
            field("new_checkout", FieldType::Bool),
            field("variant", FieldType::String),
        ],
    ));
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "checkout_flag".into(),
        method: HttpMethod::Get,
        path: "/checkout/flag".into(),
        request: "FlagRequest".into(),
        response: "FlagAnswer".into(),
        status: 200,
        steps: vec![
            Step::VerifyJwt {
                id: "f1".into(),
                token: path("input.token"),
                bearer: true,
                source: JwksSource::Keys {
                    key_envs: vec!["JWT_SIGNING_KEY".into()],
                },
                issuer: "orders".into(),
                schema: "AccessClaims".into(),
                bind: "claims".into(),
                other_issuer: None,
                metric: None,
            },
            Step::Flag {
                id: "f2".into(),
                key: "new_checkout".into(),
                subject: path("claims.sub"),
                properties: vec![set("tenant", path("claims.tid"))],
                enabled: true,
                rollout: 25,
                bind: "new_checkout".into(),
                variant_bind: Some("variant".into()),
                metric: None,
            },
            Step::Respond {
                id: "f3".into(),
                fields: vec![
                    set("new_checkout", path("new_checkout")),
                    set("variant", path("variant")),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// An invoice route: the number is taken **last**, right before it is written with, from a sequence of the company and the year
/// (`2026`), so the numbers of a year follow one another without a hole even when a run fails; the reference a person reads out
/// is the short text of the number, and the identifier is a UUID that sorts by date. Needs [`add_jwt`], whose `AccessClaims` and
/// signing key it uses.
pub fn add_invoices(p: &mut Project) {
    let mut token = field("token", FieldType::String);
    token.lenient = true; // the flow answers 401 itself
    token.source = Some(RequestSource::Header {
        name: "Authorization".into(),
    });
    p.messages.push(api("InvoiceRequest", vec![token]));
    p.messages.push(api(
        "InvoiceIssued",
        vec![
            field("number", FieldType::Int64),
            field("reference", FieldType::String),
            field("invoice_id", FieldType::Uuid),
        ],
    ));
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "issue_invoice".into(),
        method: HttpMethod::Post,
        path: "/tenant/invoices".into(),
        request: "InvoiceRequest".into(),
        response: "InvoiceIssued".into(),
        status: 201,
        steps: vec![
            Step::VerifyJwt {
                id: "v1".into(),
                token: path("input.token"),
                bearer: true,
                source: JwksSource::Keys {
                    key_envs: vec!["JWT_SIGNING_KEY".into()],
                },
                issuer: "orders".into(),
                schema: "AccessClaims".into(),
                bind: "claims".into(),
                other_issuer: None,
                metric: None,
            },
            Step::Let {
                id: "v2".into(),
                name: "invoice_id".into(),
                value_type: FieldType::Uuid,
                optional: false,
                repeated: false,
                mutable: false,
                value: call(Func::NewUuidV7, vec![]),
                metric: None,
            },
            // Last before the write: the runs of this company and year wait for one another from here.
            Step::NextNumber {
                id: "v3".into(),
                sequence: "invoices".into(),
                scope: Some(template("{claims.tid}-2026")),
                start: DEFAULT_SEQUENCE_START,
                bind: "number".into(),
                metric: None,
            },
            Step::Let {
                id: "v4".into(),
                name: "reference".into(),
                value_type: FieldType::String,
                optional: false,
                repeated: false,
                mutable: false,
                value: call(Func::ShortId, vec![path("number")]),
                metric: None,
            },
            Step::Respond {
                id: "v5".into(),
                fields: vec![
                    set("number", path("number")),
                    set("reference", path("reference")),
                    set("invoice_id", path("invoice_id")),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// A metered route: a company gets a thousand calls a month, whatever the number of replicas or of simultaneous requests. The
/// check and the use are in the same run, so two calls of the company cannot both take the last one, and what is left after the
/// call is answered. Needs [`add_jwt`], whose `AccessClaims` and signing key it uses.
pub fn add_usage(p: &mut Project) {
    let mut token = field("token", FieldType::String);
    token.lenient = true; // the flow answers 401 itself
    token.source = Some(RequestSource::Header {
        name: "Authorization".into(),
    });
    p.messages.push(api("UsageRequest", vec![token]));
    p.messages.push(api(
        "UsageView",
        vec![field("calls_left", FieldType::Int64)],
    ));
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "usage_report".into(),
        method: HttpMethod::Get,
        path: "/tenant/usage".into(),
        request: "UsageRequest".into(),
        response: "UsageView".into(),
        status: 200,
        steps: vec![
            Step::VerifyJwt {
                id: "u1".into(),
                token: path("input.token"),
                bearer: true,
                source: JwksSource::Keys {
                    key_envs: vec!["JWT_SIGNING_KEY".into()],
                },
                issuer: "orders".into(),
                schema: "AccessClaims".into(),
                bind: "claims".into(),
                other_issuer: None,
                metric: None,
            },
            Step::CheckQuota {
                id: "u2".into(),
                key: "api_calls".into(),
                tenant: path("claims.tid"),
                limit: lit(1000),
                period: UsagePeriod::Month,
                wanted: None,
                bind: Some("calls_left".into()),
                metric: None,
            },
            Step::Meter {
                id: "u3".into(),
                key: "api_calls".into(),
                tenant: path("claims.tid"),
                amount: lit(1),
                idempotency_key: None,
                metric: None,
            },
            Step::Respond {
                id: "u4".into(),
                fields: vec![set("calls_left", path("calls_left"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Adds to the first service notes that belong to a tenant and are never really deleted: the table is filtered by its
/// tenant column and keeps its deleted rows (`softDelete`), so the steps below name neither `tenant_id` nor `deleted_at`.
/// The tenant is the `tid` claim of the verified token, bound to the variable `tenant_id` that the table leans on. It needs
/// [`add_jwt`], whose `AccessClaims` and signing key it uses.
pub fn add_notes(p: &mut Project) {
    let string = || FieldType::String;
    let bearer = || {
        let mut token = field("token", string());
        token.lenient = true; // the flow answers 401 itself
        token.source = Some(RequestSource::Header {
            name: "Authorization".into(),
        });
        token
    };
    p.messages.push(api(
        "NoteCreate",
        vec![bearer(), field("slug", string()), field("body", string())],
    ));
    p.messages.push(api(
        "NoteRequest",
        vec![bearer(), field("note_id", string())],
    ));
    p.messages.push(api(
        "NoteView",
        vec![field("note_id", string()), field("body", string())],
    ));
    p.messages
        .push(api("NoteDone", vec![field("ok", FieldType::Bool)]));

    let mut note_id = Column::new("note_id", ColumnType::String);
    note_id.primary_key = true;
    let mut deleted_at = Column::new(DELETED_AT, ColumnType::Timestamp);
    deleted_at.nullable = true;
    // Rows older than the column have no slug: a unique index holds any number of nulls.
    let mut slug = Column::new("slug", ColumnType::String);
    slug.nullable = true;
    let mut notes = Table::new(
        "notes",
        vec![
            Column::new("tenant_id", ColumnType::String),
            note_id,
            slug,
            Column::new("body", ColumnType::String),
            deleted_at,
        ],
    );
    notes.tenant_column = Some("tenant_id".into());
    notes.soft_delete = true;
    notes.indexes.push(Index {
        name: "notes_tenant_slug_uq".into(),
        columns: vec!["tenant_id".into(), "slug".into()],
        unique: true,
    });
    p.services[0].tables.push(notes);

    // A token without a tenant would write rows with none: refuse it, then bind the variable the table leans on.
    let tenant = |id: &str, branch: &str, fail: &str| {
        vec![
            Step::VerifyJwt {
                id: id.into(),
                token: path("input.token"),
                bearer: true,
                source: JwksSource::Keys {
                    key_envs: vec!["JWT_SIGNING_KEY".into()],
                },
                issuer: "orders".into(),
                schema: "AccessClaims".into(),
                bind: "claims".into(),
                other_issuer: None,
                metric: None,
            },
            Step::Branch {
                id: branch.into(),
                condition: Condition::Compare {
                    left: path("claims.tid"),
                    op: CmpOp::Eq,
                    right: lit(""),
                },
                then: vec![Step::Fail {
                    id: fail.into(),
                    status: 403,
                    message: "this account has no tenant".into(),
                    code: None,
                    params: vec![],
                    retry_after: None,
                    publish: None,
                    metric: None,
                }],
                otherwise: vec![],
                metric: None,
            },
            Step::Let {
                id: format!("{id}t"),
                name: "tenant_id".into(),
                value_type: FieldType::String,
                optional: false,
                repeated: false,
                mutable: false,
                value: path("claims.tid"),
                metric: None,
            },
        ]
    };
    let sql = |id: &str,
               op: SqlOp,
               columns: &[&str],
               conditions: Vec<SqlCondition>,
               values: Vec<Assignment>,
               bind: Option<&str>| Step::Sql {
        found_bind: None,
        lock: None,
        id: id.into(),
        op,
        table: "notes".into(),
        bind: bind.map(String::from),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        many: false,
        into: None,
        conditions,
        values,
        order_by: None,
        descending: false,
        limit: None,
        missing: bind.map(|_| SqlMissing {
            status: 404,
            message: "no such note".into(),
            code: None,
            params: vec![],
        }),
        joins: vec![],
        column_as: Default::default(),
        then_by: vec![],
        order_from: None,
        limit_from: None,
        offset: None,
        cursor: vec![],
        total_bind: None,
        filter: None,
        more_bind: None,
        last_bind: None,
        conflict: vec![],
        computed: vec![],
        aggregates: vec![],
        children: vec![],
        group_by: vec![],
        measures: vec![],
        dictionary: false,
        on_conflict: vec![],
        metric: None,
    };
    let by_id = || {
        vec![SqlCondition {
            or: Vec::new(),
            ignore_accents: false,
            optional: false,
            column: "note_id".into(),
            op: CmpOp::Eq,
            value: path("input.note_id"),
            test: Default::default(),
        }]
    };
    let route = |name: &str, method, route: &str, request: &str, response: &str, steps| Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: name.into(),
        method,
        path: route.into(),
        request: request.into(),
        response: response.into(),
        status: 200,
        steps,
    };
    let routes = &mut p.services[0].routes;

    // Two notes of a tenant cannot have the same slug: the index says so, whatever arrives at the same time. A `count`
    // before the insert would let two requests through.
    let mut insert = sql(
        "n5",
        SqlOp::Insert,
        &[],
        vec![],
        vec![
            set("note_id", path("note_id")),
            set("slug", path("input.slug")),
            set("body", call(Func::SanitizeHtml, vec![path("input.body")])),
        ],
        None,
    );
    if let Step::Sql { on_conflict, .. } = &mut insert {
        on_conflict.push(SqlOnConflict {
            constraint: "notes_tenant_slug_uq".into(),
            status: 409,
            message: "a note already has this slug".into(),
            code: Some("SLUG_DEJA_UTILISE".into()),
            params: vec![],
        });
    }
    let mut steps = tenant("n1", "n2", "n3");
    steps.extend([
        Step::Let {
            id: "n4".into(),
            name: "note_id".into(),
            value_type: FieldType::String,
            optional: false,
            repeated: false,
            mutable: false,
            value: new_uuid(),
            metric: None,
        },
        // The body is rich text: what is stored (and answered) has lost its scripts and its event attributes.
        insert,
        Step::Respond {
            id: "n6".into(),
            fields: vec![
                set("note_id", path("note_id")),
                set("body", call(Func::SanitizeHtml, vec![path("input.body")])),
            ],
            status: None,
            cookies: vec![],
            headers: vec![],
            metric: None,
        },
    ]);
    routes.push(route(
        "create_note",
        HttpMethod::Post,
        "/tenant/notes",
        "NoteCreate",
        "NoteView",
        steps,
    ));

    let mut steps = tenant("n7", "n8", "n9");
    steps.extend([
        sql(
            "n10",
            SqlOp::Select,
            &["note_id", "body"],
            by_id(),
            vec![],
            Some("note"),
        ),
        Step::Respond {
            id: "n11".into(),
            fields: vec![
                set("note_id", path("note.note_id")),
                set("body", path("note.body")),
            ],
            status: None,
            cookies: vec![],
            headers: vec![],
            metric: None,
        },
    ]);
    routes.push(route(
        "get_note",
        HttpMethod::Get,
        "/tenant/notes/{note_id}",
        "NoteRequest",
        "NoteView",
        steps,
    ));

    let mut steps = tenant("n12", "n13", "n14");
    steps.extend([
        // A delete only marks the row; `RETURNING` says there was one.
        sql(
            "n15",
            SqlOp::Delete,
            &["note_id"],
            by_id(),
            vec![],
            Some("gone"),
        ),
        Step::Respond {
            id: "n16".into(),
            fields: vec![set("ok", lit(true))],
            status: None,
            cookies: vec![],
            headers: vec![],
            metric: None,
        },
    ]);
    routes.push(route(
        "delete_note",
        HttpMethod::Delete,
        "/tenant/notes/{note_id}",
        "NoteRequest",
        "NoteDone",
        steps,
    ));
}

/// Adds to the first service a page of posts with their author: two tables of a tenant (soft delete too), a left join along
/// the foreign key, a text search, a sort on two columns, and a page cut by a keyset cursor taken from the request, with the
/// total and whether a page follows. The tenant and `deleted_at` rules of both tables are applied by the generator. It needs
/// [`add_jwt`], whose `AccessClaims` and signing key it uses.
pub fn add_sql_reads(p: &mut Project) {
    let string = || FieldType::String;
    let bearer = || {
        let mut token = field("token", string());
        token.lenient = true; // the flow answers 401 itself
        token.source = Some(RequestSource::Header {
            name: "Authorization".into(),
        });
        token
    };
    let optional = |name: &str, ty: FieldType| {
        let mut f = field(name, ty);
        f.optional = true;
        f
    };
    let mut repeated_items = msg_field("items", "PostItem");
    repeated_items.repeated = true;
    p.messages.push(api(
        "PostsQuery",
        vec![
            bearer(),
            // Absent, the search is empty and matches every title.
            {
                let mut search = field("search", string());
                search.lenient = true;
                search
            },
            optional("page_size", FieldType::Int32),
            optional("after_title", string()),
            optional("after_id", string()),
        ],
    ));
    p.messages.push(api(
        "PostItem",
        vec![
            field("post_id", string()),
            field("title", string()),
            optional("authors_name", string()),
        ],
    ));
    p.messages.push(api(
        "PostsPage",
        vec![
            repeated_items,
            field("total", FieldType::Int64),
            field("more", FieldType::Bool),
            optional("next_title", string()),
            optional("next_id", string()),
        ],
    ));

    let tenant_table = |name: &str, columns: Vec<Column>| {
        let mut t = Table::new(name, columns);
        t.tenant_column = Some("tenant_id".into());
        t.soft_delete = true;
        t
    };
    let deleted_at = || {
        let mut c = Column::new(DELETED_AT, ColumnType::Timestamp);
        c.nullable = true;
        c
    };
    let mut author_id = Column::new("author_id", ColumnType::String);
    author_id.primary_key = true;
    let authors = tenant_table(
        "authors",
        vec![
            Column::new("tenant_id", ColumnType::String),
            author_id,
            Column::new("name", ColumnType::String),
            deleted_at(),
        ],
    );
    let mut post_id = Column::new("post_id", ColumnType::String);
    post_id.primary_key = true;
    let mut author = Column::new("author_id", ColumnType::String);
    author.nullable = true;
    let mut posts = tenant_table(
        "posts",
        vec![
            Column::new("tenant_id", ColumnType::String),
            post_id,
            Column::new("title", ColumnType::String),
            author,
            deleted_at(),
        ],
    );
    posts.foreign_keys.push(ForeignKey {
        name: "fk_posts_author".into(),
        columns: vec!["author_id".into()],
        ref_table: "authors".into(),
        ref_columns: vec!["author_id".into()],
        on_delete: ReferentialAction::NoAction,
        on_update: ReferentialAction::NoAction,
    });
    p.services[0].tables.push(authors);
    p.services[0].tables.push(posts);

    let steps = vec![
        Step::VerifyJwt {
            id: "q1".into(),
            token: path("input.token"),
            bearer: true,
            source: JwksSource::Keys {
                key_envs: vec!["JWT_SIGNING_KEY".into()],
            },
            issuer: "orders".into(),
            schema: "AccessClaims".into(),
            bind: "claims".into(),
            other_issuer: None,
            metric: None,
        },
        Step::Branch {
            id: "q2".into(),
            condition: Condition::Compare {
                left: path("claims.tid"),
                op: CmpOp::Eq,
                right: lit(""),
            },
            then: vec![Step::Fail {
                id: "q3".into(),
                status: 403,
                message: "this account has no tenant".into(),
                code: None,
                params: vec![],
                retry_after: None,
                publish: None,
                metric: None,
            }],
            otherwise: vec![],
            metric: None,
        },
        // The rights of the caller: the token must carry the `reader` role.
        Step::RequirePermission {
            id: "q3b".into(),
            claims: path("claims.roles"),
            permission: "reader".into(),
            status: 403,
            message: "this account cannot read posts".into(),
            metric: None,
        },
        Step::Let {
            id: "q4".into(),
            name: "tenant_id".into(),
            value_type: FieldType::String,
            optional: false,
            repeated: false,
            mutable: false,
            value: path("claims.tid"),
            metric: None,
        },
        Step::Sql {
            found_bind: None,
            lock: None,
            id: "q5".into(),
            op: SqlOp::Select,
            table: "posts".into(),
            bind: Some("posts".into()),
            columns: vec!["post_id".into(), "title".into(), "authors.name".into()],
            many: true,
            into: Some("PostItem".into()),
            conditions: vec![SqlCondition {
                or: Vec::new(),
                ignore_accents: false,
                optional: false,
                column: "title".into(),
                op: CmpOp::Eq,
                value: call(Func::Lower, vec![path("input.search")]),
                test: SqlTest::Contains,
            }],
            values: vec![],
            order_by: Some("title".into()),
            descending: false,
            limit: Some(50),
            missing: None,
            column_as: Default::default(),
            joins: vec![SqlJoin {
                kind: SqlJoinKind::Left,
                table: "authors".into(),
                alias: None,
                on: vec![SqlJoinOn {
                    column: "author_id".into(),
                    ref_column: "author_id".into(),
                }],
            }],
            then_by: vec![SqlSort {
                column: "post_id".into(),
                descending: false,
            }],
            order_from: None,
            // An absent page size is 20: an operation stands where a number is expected.
            limit_from: Some(call(Func::Default, vec![path("input.page_size"), lit(20)])),
            offset: None,
            cursor: vec![path("input.after_title"), path("input.after_id")],
            total_bind: Some("total".into()),
            filter: None,
            more_bind: Some("more".into()),
            last_bind: Some("last".into()),
            conflict: vec![],
            computed: vec![],
            aggregates: vec![],
            children: vec![],
            group_by: vec![],
            measures: vec![],
            dictionary: false,
            on_conflict: vec![],
            metric: None,
        },
        Step::Respond {
            id: "q6".into(),
            fields: vec![
                set("items", path("posts")),
                set("total", path("total")),
                set("more", path("more")),
                set("next_title", path("last.title")),
                set("next_id", path("last.post_id")),
            ],
            status: None,
            cookies: vec![],
            headers: vec![],
            metric: None,
        },
    ];
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "list_posts".into(),
        method: HttpMethod::Get,
        path: "/tenant/posts".into(),
        request: "PostsQuery".into(),
        response: "PostsPage".into(),
        status: 200,
        steps,
    });
}

/// An SQL step that reads, with nothing set but what every read has: the caller fills in the rest.
fn sql_read(id: &str, op: SqlOp, table: &str, bind: &str) -> Step {
    Step::Sql {
        found_bind: None,
        lock: None,
        id: id.into(),
        op,
        table: table.into(),
        bind: Some(bind.into()),
        columns: vec![],
        many: false,
        into: None,
        conditions: vec![],
        values: vec![],
        order_by: None,
        descending: false,
        limit: None,
        missing: None,
        joins: vec![],
        column_as: Default::default(),
        then_by: vec![],
        order_from: None,
        limit_from: None,
        offset: None,
        cursor: vec![],
        total_bind: None,
        filter: None,
        more_bind: None,
        last_bind: None,
        conflict: vec![],
        computed: vec![],
        aggregates: vec![],
        children: vec![],
        group_by: vec![],
        measures: vec![],
        dictionary: false,
        on_conflict: vec![],
        metric: None,
    }
}

/// Answers shaped for a front end, with typed steps only (no `code`, no `raw`): `GET /tenant/purchase-orders` lists the
/// purchase orders of the caller's tenant, and `GET /tenant/purchase-orders/{id}` gives one. They need [`add_jwt`] and
/// [`add_sql_reads`] (the claims, the tenant). What each shows:
///
/// - **a nested object per row** from a joined table (`supplier`), and one that is `null` when a left join finds nothing
///   (`warehouse`, an optional field): the columns are named `supplier.code` in `columnAs`;
/// - **a list per row** (`lines`, a child read in one query for the whole page), with a computed field of its own;
/// - **aggregates per row** over a child table: a count, a count with a filter that compares two columns, a sum of a
///   product;
/// - **computed fields**: a boolean (`is_late`), a value picked after thresholds (`progress`);
/// - **free JSON** (`conditions`, a `jsonb` column written as it is) and **a list of plain values** (`tags`, a `jsonb`
///   array), and a numeric key (`id`, a `bigint`) that stays a JSON number;
/// - **an `aggregate` step**: one row of measures (`stats`), one row per group and per day in a time zone (`per_day`),
///   and a dictionary (`by_status`);
/// - **an object built field by field** (`page`, with `pageCount`), and **a list built in a loop** (`append`).
pub fn add_nested_reads(p: &mut Project) {
    let string = || FieldType::String;
    let int64 = || FieldType::Int64;
    let optional = |mut f: Field| {
        f.optional = true;
        f
    };
    let repeated = |mut f: Field| {
        f.repeated = true;
        f
    };
    let bearer = || {
        let mut token = field("token", string());
        token.lenient = true; // the flow answers 401 itself
        token.source = Some(RequestSource::Header {
            name: "Authorization".into(),
        });
        token
    };
    let column = |name: &str| SqlExpr::Column {
        column: name.into(),
    };
    let value = |value: Expr| SqlExpr::Value { value };
    let compare = |left: SqlExpr, op: CmpOp, right: SqlExpr| SqlExpr::Compare {
        op,
        left: Box::new(left),
        right: Box::new(right),
    };
    let times = |left: SqlExpr, right: SqlExpr| SqlExpr::Arith {
        op: SqlArith::Mul,
        left: Box::new(left),
        right: Box::new(right),
    };

    // ---- schemas ----
    p.messages.extend([
        api(
            "PurchaseOrdersQuery",
            vec![
                bearer(),
                optional(field("page", FieldType::Int32)),
                optional(field("page_size", FieldType::Int32)),
            ],
        ),
        api("PurchaseOrderQuery", vec![bearer(), field("id", int64())]),
        api(
            "SupplierRef",
            vec![
                field("id", FieldType::Uuid),
                field("code", string()),
                field("name", string()),
            ],
        ),
        api(
            "WarehouseRef",
            vec![
                field("id", FieldType::Uuid),
                field("code", string()),
                field("name", string()),
            ],
        ),
        api(
            "PurchaseOrderLine",
            vec![
                field("id", FieldType::Uuid),
                field("sku", string()),
                field("ordered_qty", FieldType::Int32),
                field("received_qty", FieldType::Int32),
                field("line_amount", int64()),
            ],
        ),
        api(
            "PurchaseOrderItem",
            vec![
                field("id", int64()),
                field("number", string()),
                field("status", string()),
                msg_field("supplier", "SupplierRef"),
                // `null` when the order has no warehouse yet.
                optional(msg_field("warehouse", "WarehouseRef")),
                repeated(msg_field("lines", "PurchaseOrderLine")),
                field("line_count", int64()),
                field("lines_received", int64()),
                field("total_amount", int64()),
                field("is_late", FieldType::Bool),
                field("progress", string()),
                optional(field("conditions", FieldType::Json)),
                repeated(field("tags", string())),
            ],
        ),
        api(
            "PageInfo",
            vec![
                field("number", int64()),
                field("size", int64()),
                field("total_items", int64()),
                field("total_pages", int64()),
            ],
        ),
        api(
            "DayCount",
            vec![field("date", string()), field("count", int64())],
        ),
        api(
            "PurchaseOrdersPage",
            vec![
                repeated(msg_field("items", "PurchaseOrderItem")),
                msg_field("page", "PageInfo"),
                field("by_status", FieldType::map_of(int64())),
                repeated(msg_field("per_day", "DayCount")),
            ],
        ),
        api(
            "PurchaseOrderHead",
            vec![
                field("id", int64()),
                field("number", string()),
                field("status", string()),
                msg_field("supplier", "SupplierRef"),
                optional(msg_field("warehouse", "WarehouseRef")),
                optional(field("conditions", FieldType::Json)),
            ],
        ),
        api(
            "PurchaseOrderStats",
            vec![
                field("line_count", int64()),
                field("received_count", int64()),
                field("ordered_qty", int64()),
                optional(field("highest_price", int64())),
            ],
        ),
        api(
            "PendingLine",
            vec![
                field("sku", string()),
                field("missing_qty", FieldType::Int32),
            ],
        ),
        api(
            "PurchaseOrderDetail",
            vec![
                msg_field("order", "PurchaseOrderHead"),
                repeated(msg_field("lines", "PurchaseOrderLine")),
                msg_field("stats", "PurchaseOrderStats"),
                repeated(msg_field("pending", "PendingLine")),
            ],
        ),
    ]);

    // ---- tables: each belongs to a tenant; the orders and the suppliers keep their deleted rows ----
    let key = |name: &str, ty: ColumnType| {
        let mut c = Column::new(name, ty);
        c.primary_key = true;
        c
    };
    let nullable = |name: &str, ty: ColumnType| {
        let mut c = Column::new(name, ty);
        c.nullable = true;
        c
    };
    let with_default = |name: &str, ty: ColumnType, default: &str| {
        let mut c = Column::new(name, ty);
        c.default = Some(default.into());
        c
    };
    let tenant_table = |name: &str, soft_delete: bool, mut columns: Vec<Column>| {
        columns.insert(0, Column::new("tenant_id", ColumnType::String));
        if soft_delete {
            columns.push(nullable(DELETED_AT, ColumnType::Timestamp));
        }
        let mut t = Table::new(name, columns);
        t.tenant_column = Some("tenant_id".into());
        t.soft_delete = soft_delete;
        t
    };
    let foreign_key = |name: &str, column: &str, table: &str, ref_column: &str| ForeignKey {
        name: name.into(),
        columns: vec![column.into()],
        ref_table: table.into(),
        ref_columns: vec![ref_column.into()],
        on_delete: ReferentialAction::NoAction,
        on_update: ReferentialAction::NoAction,
    };
    let index = |name: &str, columns: &[&str]| Index {
        name: name.into(),
        columns: columns.iter().map(|c| (*c).to_string()).collect(),
        unique: false,
    };
    let suppliers = tenant_table(
        "suppliers",
        true,
        vec![
            key("supplier_id", ColumnType::Uuid),
            Column::new("code", ColumnType::String),
            Column::new("name", ColumnType::String),
        ],
    );
    let warehouses = tenant_table(
        "warehouses",
        false,
        vec![
            key("warehouse_id", ColumnType::Uuid),
            Column::new("code", ColumnType::String),
            Column::new("name", ColumnType::String),
        ],
    );
    let mut purchase_orders = tenant_table(
        "purchase_orders",
        true,
        vec![
            // A numeric key: a number in the JSON of the answer.
            key("po_id", ColumnType::Int64),
            Column::new("number", ColumnType::String),
            with_default("status", ColumnType::String, "'draft'"),
            Column::new("supplier_id", ColumnType::Uuid),
            nullable("warehouse_id", ColumnType::Uuid),
            nullable("expected_at", ColumnType::Timestamp),
            // Free JSON, and a JSON array of texts.
            nullable("conditions", ColumnType::Jsonb),
            with_default("tags", ColumnType::Jsonb, "'[]'::jsonb"),
            with_default("created_at", ColumnType::Timestamp, "now()"),
        ],
    );
    purchase_orders.foreign_keys.extend([
        foreign_key("fk_po_supplier", "supplier_id", "suppliers", "supplier_id"),
        foreign_key(
            "fk_po_warehouse",
            "warehouse_id",
            "warehouses",
            "warehouse_id",
        ),
    ]);
    purchase_orders.indexes.extend([
        index("idx_po_supplier", &["supplier_id"]),
        index("idx_po_warehouse", &["warehouse_id"]),
    ]);
    let mut lines = tenant_table(
        "purchase_order_lines",
        false,
        vec![
            key("line_id", ColumnType::Uuid),
            Column::new("po_id", ColumnType::Int64),
            Column::new("sku", ColumnType::String),
            Column::new("ordered_qty", ColumnType::Int32),
            with_default("received_qty", ColumnType::Int32, "0"),
            Column::new("unit_price", ColumnType::Int64),
        ],
    );
    lines.foreign_keys.push(foreign_key(
        "fk_po_line_order",
        "po_id",
        "purchase_orders",
        "po_id",
    ));
    lines.indexes.push(index("idx_po_line_order", &["po_id"]));
    p.services[0]
        .tables
        .extend([suppliers, warehouses, purchase_orders, lines]);

    // ---- what both routes start with: the caller, and its tenant ----
    let prelude = |prefix: &str| {
        vec![
            Step::VerifyJwt {
                id: format!("{prefix}1"),
                token: path("input.token"),
                bearer: true,
                source: JwksSource::Keys {
                    key_envs: vec!["JWT_SIGNING_KEY".into()],
                },
                issuer: "orders".into(),
                schema: "AccessClaims".into(),
                bind: "claims".into(),
                other_issuer: None,
                metric: None,
            },
            Step::Branch {
                id: format!("{prefix}2"),
                condition: Condition::Compare {
                    left: path("claims.tid"),
                    op: CmpOp::Eq,
                    right: lit(""),
                },
                then: vec![Step::Fail {
                    id: format!("{prefix}3"),
                    status: 403,
                    message: "this account has no tenant".into(),
                    code: None,
                    params: vec![],
                    retry_after: None,
                    publish: None,
                    metric: None,
                }],
                otherwise: vec![],
                metric: None,
            },
            Step::Let {
                id: format!("{prefix}4"),
                name: "tenant_id".into(),
                value_type: FieldType::String,
                optional: false,
                repeated: false,
                mutable: false,
                value: path("claims.tid"),
                metric: None,
            },
        ]
    };
    let let_int = |id: &str, name: &str, value: Expr| Step::Let {
        id: id.into(),
        name: name.into(),
        value_type: FieldType::Int64,
        optional: false,
        repeated: false,
        mutable: false,
        value,
        metric: None,
    };
    // The supplier and the warehouse of an order, as nested fields: `supplier.code` fills `supplier { code }`.
    let order_columns = || -> Vec<String> {
        [
            "po_id",
            "number",
            "status",
            "conditions",
            "suppliers.supplier_id",
            "suppliers.code",
            "suppliers.name",
            "warehouses.warehouse_id",
            "warehouses.code",
            "warehouses.name",
        ]
        .map(String::from)
        .to_vec()
    };
    let order_names = || -> std::collections::BTreeMap<String, String> {
        [
            ("po_id", "id"),
            ("suppliers.supplier_id", "supplier.id"),
            ("suppliers.code", "supplier.code"),
            ("suppliers.name", "supplier.name"),
            ("warehouses.warehouse_id", "warehouse.id"),
            ("warehouses.code", "warehouse.code"),
            ("warehouses.name", "warehouse.name"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    };
    let order_joins = || {
        vec![
            SqlJoin {
                kind: SqlJoinKind::Inner,
                table: "suppliers".into(),
                alias: None,
                on: vec![SqlJoinOn {
                    column: "supplier_id".into(),
                    ref_column: "supplier_id".into(),
                }],
            },
            // No warehouse: the row stays, and its `warehouse` is null.
            SqlJoin {
                kind: SqlJoinKind::Left,
                table: "warehouses".into(),
                alias: None,
                on: vec![SqlJoinOn {
                    column: "warehouse_id".into(),
                    ref_column: "warehouse_id".into(),
                }],
            },
        ]
    };
    let to_order = || {
        vec![SqlJoinOn {
            column: "po_id".into(),
            ref_column: "po_id".into(),
        }]
    };
    let line_amount = || SqlComputed {
        field: "line_amount".into(),
        expr: times(column("ordered_qty"), column("unit_price")),
    };
    let received = || compare(column("received_qty"), CmpOp::Ge, column("ordered_qty"));

    // ---- GET /tenant/purchase-orders ----
    let mut list = sql_read("n7", SqlOp::Select, "purchase_orders", "orders");
    if let Step::Sql {
        columns,
        column_as,
        joins,
        many,
        into,
        order_by,
        limit,
        limit_from,
        offset,
        total_bind,
        computed,
        aggregates,
        children,
        ..
    } = &mut list
    {
        *columns = order_columns();
        columns.push("tags".into());
        *column_as = order_names();
        *joins = order_joins();
        *many = true;
        *into = Some("PurchaseOrderItem".into());
        *order_by = Some("number".into());
        *limit = Some(100);
        *limit_from = Some(path("size"));
        // The rows of the pages before: (number - 1) * size.
        *offset = Some(call(
            Func::Mul,
            vec![call(Func::Sub, vec![path("number"), lit(1)]), path("size")],
        ));
        *total_bind = Some("total".into());
        *computed = vec![
            // Late: expected before now, and not received. No expected date: not late.
            SqlComputed {
                field: "is_late".into(),
                expr: SqlExpr::Coalesce {
                    args: vec![
                        SqlExpr::And {
                            all: vec![
                                compare(column("expected_at"), CmpOp::Lt, value(Expr::Now)),
                                compare(column("status"), CmpOp::Ne, value(lit("received"))),
                            ],
                        },
                        value(lit(false)),
                    ],
                },
            },
            // A value picked after the status.
            SqlComputed {
                field: "progress".into(),
                expr: SqlExpr::Case {
                    cases: vec![
                        SqlCase {
                            when: compare(column("status"), CmpOp::Eq, value(lit("received"))),
                            then: value(lit("done")),
                        },
                        SqlCase {
                            when: compare(column("status"), CmpOp::Eq, value(lit("draft"))),
                            then: value(lit("not_started")),
                        },
                    ],
                    otherwise: Box::new(value(lit("in_progress"))),
                },
            },
        ];
        *aggregates = vec![
            SqlAggregate {
                field: "line_count".into(),
                func: SqlAggFunc::Count,
                table: "purchase_order_lines".into(),
                on: to_order(),
                expr: None,
                conditions: vec![],
                filter: None,
            },
            // Only the lines received in full.
            SqlAggregate {
                field: "lines_received".into(),
                func: SqlAggFunc::Count,
                table: "purchase_order_lines".into(),
                on: to_order(),
                expr: None,
                conditions: vec![],
                filter: Some(received()),
            },
            SqlAggregate {
                field: "total_amount".into(),
                func: SqlAggFunc::Sum,
                table: "purchase_order_lines".into(),
                on: to_order(),
                expr: Some(times(column("ordered_qty"), column("unit_price"))),
                conditions: vec![],
                filter: None,
            },
        ];
        // The lines of every order of the page, in one query.
        *children = vec![SqlChild {
            field: "lines".into(),
            table: "purchase_order_lines".into(),
            on: to_order(),
            columns: ["line_id", "sku", "ordered_qty", "received_qty"]
                .map(String::from)
                .to_vec(),
            column_as: [("line_id".to_string(), "id".to_string())].into(),
            joins: vec![],
            conditions: vec![],
            order_by: Some("sku".into()),
            descending: false,
            then_by: vec![],
            limit: None,
            computed: vec![line_amount()],
            aggregates: vec![],
            children: vec![],
        }];
    }
    // `{ "draft": 3, "confirmed": 7 }`
    let mut by_status = sql_read("n8", SqlOp::Aggregate, "purchase_orders", "by_status");
    if let Step::Sql {
        group_by,
        measures,
        dictionary,
        ..
    } = &mut by_status
    {
        *group_by = vec![SqlComputed {
            field: "status".into(),
            expr: column("status"),
        }];
        *measures = vec![SqlMeasure {
            field: "count".into(),
            func: SqlAggFunc::Count,
            expr: None,
            filter: None,
        }];
        *dictionary = true;
    }
    // `[{ "date": "2026-11-14", "count": 12 }]`: the orders created each day, as the days are in Paris.
    let mut per_day = sql_read("n9", SqlOp::Aggregate, "purchase_orders", "per_day");
    if let Step::Sql {
        group_by,
        measures,
        many,
        into,
        ..
    } = &mut per_day
    {
        *group_by = vec![SqlComputed {
            field: "date".into(),
            expr: SqlExpr::Bucket {
                expr: Box::new(column("created_at")),
                unit: SqlBucket::Day,
                time_zone: "Europe/Paris".into(),
            },
        }];
        *measures = vec![SqlMeasure {
            field: "count".into(),
            func: SqlAggFunc::Count,
            expr: None,
            filter: None,
        }];
        *many = true;
        *into = Some("DayCount".into());
    }
    let mut steps = prelude("n");
    steps.extend([
        // The page asked: the first one, of 20 rows, unless the request says otherwise.
        let_int(
            "n5",
            "number",
            call(
                Func::Max,
                vec![
                    call(
                        Func::ToInt64,
                        vec![call(Func::Default, vec![path("input.page"), lit(1)])],
                    ),
                    lit(1),
                ],
            ),
        ),
        let_int(
            "n6",
            "size",
            call(
                Func::Min,
                vec![
                    call(
                        Func::Max,
                        vec![
                            call(
                                Func::ToInt64,
                                vec![call(Func::Default, vec![path("input.page_size"), lit(20)])],
                            ),
                            lit(1),
                        ],
                    ),
                    lit(100),
                ],
            ),
        ),
        list,
        by_status,
        per_day,
        Step::Respond {
            id: "n10".into(),
            fields: vec![
                set("items", path("orders")),
                // An object built field by field.
                set(
                    "page",
                    Expr::Object {
                        schema: "PageInfo".into(),
                        fields: vec![
                            set("number", path("number")),
                            set("size", path("size")),
                            set("total_items", path("total")),
                            set(
                                "total_pages",
                                call(Func::PageCount, vec![path("total"), path("size")]),
                            ),
                        ],
                    },
                ),
                set("by_status", path("by_status")),
                set("per_day", path("per_day")),
            ],
            status: None,
            cookies: vec![],
            headers: vec![],
            metric: None,
        },
    ]);
    let route = |name: &str, path: &str, request: &str, response: &str, steps: Vec<Step>| Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: name.into(),
        method: HttpMethod::Get,
        path: path.into(),
        request: request.into(),
        response: response.into(),
        status: 200,
        steps,
    };
    p.services[0].routes.push(route(
        "list_purchase_orders",
        "/tenant/purchase-orders",
        "PurchaseOrdersQuery",
        "PurchaseOrdersPage",
        steps,
    ));

    // ---- GET /tenant/purchase-orders/{id} ----
    let of_order = || vec![SqlCondition::new("po_id", CmpOp::Eq, path("input.id"))];
    let mut head = sql_read("d5", SqlOp::Select, "purchase_orders", "order");
    if let Step::Sql {
        columns,
        column_as,
        joins,
        into,
        conditions,
        missing,
        ..
    } = &mut head
    {
        *columns = order_columns();
        *column_as = order_names();
        *joins = order_joins();
        *into = Some("PurchaseOrderHead".into());
        *conditions = of_order();
        *missing = Some(SqlMissing {
            status: 404,
            message: "no such purchase order".into(),
            code: Some("PURCHASE_ORDER_NOT_FOUND".into()),
            params: vec![],
        });
    }
    let mut order_lines = sql_read("d6", SqlOp::Select, "purchase_order_lines", "lines");
    if let Step::Sql {
        columns,
        column_as,
        many,
        into,
        conditions,
        order_by,
        computed,
        ..
    } = &mut order_lines
    {
        *columns = ["line_id", "sku", "ordered_qty", "received_qty"]
            .map(String::from)
            .to_vec();
        *column_as = [("line_id".to_string(), "id".to_string())].into();
        *many = true;
        *into = Some("PurchaseOrderLine".into());
        *conditions = of_order();
        *order_by = Some("sku".into());
        *computed = vec![line_amount()];
    }
    // One row of measures over the lines of the order: counts (one with a filter), a sum, a maximum (null with no line).
    let mut stats = sql_read("d7", SqlOp::Aggregate, "purchase_order_lines", "stats");
    if let Step::Sql {
        into,
        conditions,
        measures,
        ..
    } = &mut stats
    {
        *into = Some("PurchaseOrderStats".into());
        *conditions = of_order();
        let measure =
            |field: &str, func, expr: Option<SqlExpr>, filter: Option<SqlExpr>| SqlMeasure {
                field: field.into(),
                func,
                expr,
                filter,
            };
        *measures = vec![
            measure("line_count", SqlAggFunc::Count, None, None),
            measure("received_count", SqlAggFunc::Count, None, Some(received())),
            measure(
                "ordered_qty",
                SqlAggFunc::Sum,
                Some(column("ordered_qty")),
                None,
            ),
            measure(
                "highest_price",
                SqlAggFunc::Max,
                Some(column("unit_price")),
                None,
            ),
        ];
    }
    let mut steps = prelude("d");
    steps.extend([
        head,
        order_lines,
        stats,
        // A list built in a loop: what is still to receive, line by line.
        Step::Let {
            id: "d8".into(),
            name: "pending".into(),
            value_type: FieldType::Message {
                name: "PendingLine".into(),
            },
            optional: false,
            repeated: true,
            mutable: true,
            value: lit(Value::Array(vec![])),
            metric: None,
        },
        Step::ForEach {
            id: "d9".into(),
            item: "line".into(),
            list: path("lines"),
            steps: vec![Step::Branch {
                id: "d10".into(),
                condition: Condition::Compare {
                    left: path("line.received_qty"),
                    op: CmpOp::Lt,
                    right: path("line.ordered_qty"),
                },
                then: vec![Step::Append {
                    id: "d11".into(),
                    list: "pending".into(),
                    value: Expr::Object {
                        schema: "PendingLine".into(),
                        fields: vec![
                            set("sku", path("line.sku")),
                            set(
                                "missing_qty",
                                call(
                                    Func::Sub,
                                    vec![path("line.ordered_qty"), path("line.received_qty")],
                                ),
                            ),
                        ],
                    },
                    metric: None,
                }],
                otherwise: vec![],
                metric: None,
            }],
            metric: None,
        },
        Step::Respond {
            id: "d12".into(),
            fields: vec![
                set("order", path("order")),
                set("lines", path("lines")),
                set("stats", path("stats")),
                set("pending", path("pending")),
            ],
            status: None,
            cookies: vec![],
            headers: vec![],
            metric: None,
        },
    ]);
    p.services[0].routes.push(route(
        "get_purchase_order",
        "/tenant/purchase-orders/{id}",
        "PurchaseOrderQuery",
        "PurchaseOrderDetail",
        steps,
    ));
}

/// Adds a mail service, `Mailer`, and what feeds it: `signup` (see [`add_signup`]) now publishes `accounts.registered`, and
/// `Mailer` mails each of those events with a welcome. The service is a ready-made one (`kind: mta`): its consumer has a
/// mail rule instead of steps, and the mail is a template of the service. It needs [`add_signup`].
pub fn add_mailer(p: &mut Project) {
    let string = || FieldType::String;
    p.messages.push(event(
        "AccountRegistered",
        vec![
            field("user_id", string()),
            field("email", string()),
            field("name", string()),
        ],
    ));
    p.topics.push(topic(
        "accounts.registered",
        "AccountRegistered",
        "user_id",
        "Orders",
        460.0,
        460.0,
    ));
    let signup = p.services[0]
        .routes
        .iter_mut()
        .find(|r| r.name == "signup")
        .expect("add_signup first");
    // After the hash, which holds no connection: the event is queued with the transaction, and goes out once the account is.
    signup.steps.insert(
        2,
        Step::Let {
            id: "m1".into(),
            name: "user_id".into(),
            value_type: FieldType::String,
            optional: false,
            repeated: false,
            mutable: false,
            value: new_uuid(),
            metric: None,
        },
    );
    signup.steps.insert(
        3,
        Step::Publish {
            id: "m2".into(),
            topic: "accounts.registered".into(),
            payload: vec![
                set("user_id", path("user_id")),
                set("email", path("input.email")),
                set("name", path("input.company.name")),
            ],
            metric: None,
        },
    );
    p.services.push(Service {
        name: "Mailer".into(),
        port: 50054,
        rpcs: vec![],
        http_port: Some(8084),
        routes: vec![],
        tables: vec![],
        dropped_tables: vec![],
        search_indexes: vec![],
        memory: None,
        consumers: vec![Consumer {
            name: "welcome".into(),
            topic: "accounts.registered".into(),
            group_id: None,
            idempotent_on: None,
            retry: None,
            mail: Some(MailRule {
                recipient: "email".into(),
                optional_recipient: false,
                dedup_field: "user_id".into(),
                dedup_fallback: DedupFallback::Recipient,
                sender_company_via: Some("name".into()),
                reply_to: None,
                sender: None,
                mailbox: None,
                mailbox_optional: false,
                tags: vec![],
            }),
            steps: vec![],
        }],
        jobs: vec![],
        position: Position { x: 920.0, y: 460.0 },
        kind: ServiceKind::Mta,
        senders: vec![],
        templates: vec![MailTemplate {
            event_type: "accounts.registered".into(),
            subject: "Welcome, {{ name }}".into(),
            html: "<p>Hello {{ name }},</p>\n<p>Your account <b>{{ email }}</b> is ready.</p>\n"
                .into(),
            text: "Hello {{ name }},\n\nYour account {{ email }} is ready.\n".into(),
            design: None,
        }],
        realtime: None,
        challenge: None,
        compression: false,
        graphql: false,
        graphql_sources: Vec::new(),
        graphql_path: None,
        graphql_tenant_claim: None,
        graphql_forward_headers: Vec::new(),
        graphql_roots: Vec::new(),
        graphql_mutation_roles: Default::default(),
        fragments: Vec::new(),
        jwks_publish: None,
        mail_failure_topic: None,
    });
}

/// Makes the welcome mail of `Mailer` a composed one: a heading, a paragraph, a button, a divider, two columns and a footer,
/// with variables of the event in the texts. The hand-written HTML and text it replaces are gone from the project (they
/// are derived). It needs [`add_mailer`].
pub fn add_mail_design(p: &mut Project) {
    use crate::maildesign::{MailBlock, MailColumn, MailDesign, MailSettings};
    let mailer = p
        .services
        .iter_mut()
        .find(|s| s.name == "Mailer")
        .expect("add_mailer first");
    let template = &mut mailer.templates[0];
    template.html.clear();
    template.text.clear();
    template.design = Some(MailDesign {
        settings: MailSettings {
            preheader: "Your account {{ email }} is ready".into(),
            footer: "You receive this mail because {{ email }} signed up.".into(),
            ..Default::default()
        },
        blocks: vec![
            MailBlock::heading("Welcome, {{ name }}"),
            MailBlock::paragraph("Your account {{ email }} is ready."),
            MailBlock::button("Open my account", "https://example.com/login"),
            MailBlock::divider(),
            MailBlock::Columns {
                columns: vec![
                    MailColumn {
                        blocks: vec![MailBlock::paragraph("Questions? Reply to this mail.")],
                    },
                    MailColumn {
                        blocks: vec![MailBlock::image(
                            "https://example.com/logo.png",
                            "Company logo",
                        )],
                    },
                ],
            },
        ],
    });
}

/// Adds a ready-made real-time service (`kind: realtime`): the browsers open `GET /v1/events` and the API's events,
/// published on a channel of DragonflyDB, are pushed to the ones they are for.
pub fn add_realtime(p: &mut Project) {
    p.services.push(Service {
        name: "Realtime".into(),
        port: 50055,
        rpcs: vec![],
        http_port: Some(8085),
        routes: vec![],
        tables: vec![],
        dropped_tables: vec![],
        search_indexes: vec![],
        memory: None,
        consumers: vec![],
        jobs: vec![],
        position: Position { x: 920.0, y: 640.0 },
        kind: ServiceKind::Realtime,
        templates: vec![],
        senders: vec![],
        realtime: Some(RealtimeConfig::default()),
        challenge: None,
        compression: false,
        graphql: false,
        graphql_sources: Vec::new(),
        graphql_path: None,
        graphql_tenant_claim: None,
        graphql_forward_headers: Vec::new(),
        graphql_roots: Vec::new(),
        graphql_mutation_roles: Default::default(),
        fragments: Vec::new(),
        jwks_publish: None,
        mail_failure_topic: None,
    });
}

/// Adds a real-time service and makes `Orders.CreateOrder` push `orders.created` to the browsers that may view orders: the
/// event is sent through the channel of that service once the order is committed.
pub fn add_live_events(p: &mut Project) {
    if !p.services.iter().any(|s| s.kind == ServiceKind::Realtime) {
        add_realtime(p);
    }
    let orders = p
        .services
        .iter_mut()
        .find(|s| s.name == "Orders")
        .expect("the Orders service");
    let create = orders
        .rpcs
        .iter_mut()
        .find(|r| r.name == "CreateOrder")
        .expect("the CreateOrder RPC");
    let at = create
        .steps
        .iter()
        .position(|s| matches!(s, Step::Respond { .. }))
        .unwrap_or(create.steps.len());
    create.steps.insert(
        at,
        Step::PublishLive {
            id: "o3b".into(),
            service: "Realtime".into(),
            event: "orders.created".into(),
            account_id: None,
            tenant_id: None,
            permission: Some("orders.view".into()),
            account_ids: None,
            origin: None,
            data: vec![set("id", path("order_id"))],
            metric: None,
        },
    );
    // The rights of an account changed: its open streams read them again (without `permissions`, they would close).
    create.steps.insert(
        at + 1,
        Step::LiveGrants {
            id: "o3e".into(),
            service: "Realtime".into(),
            account_id: path("order_id"),
            tenant_id: None,
            permissions: Some(Expr::Literal {
                value: serde_json::json!(["orders.view"]),
            }),
            metric: None,
        },
    );
    // The trace the real-time service reads to keep a stream open, and its deletion at logout.
    create.steps.insert(
        at + 1,
        Step::SessionTrace {
            id: "o3c".into(),
            service: "Realtime".into(),
            session_id: path("order_id"),
            account_id: path("order_id"),
            tenant_id: None,
            ttl_seconds: Expr::Literal {
                value: serde_json::json!(900),
            },
            metric: None,
        },
    );
    create.steps.insert(
        at + 2,
        Step::SessionRevoke {
            id: "o3d".into(),
            service: "Realtime".into(),
            session_id: path("order_id"),
            metric: None,
        },
    );
}

/// Adds to the first service the logic of a flow without a line of code: a route that takes a list of order lines,
/// checks each one with conditions (`or`, `empty`, comparisons), stores it in a loop (`forEach`: one insert per
/// element, all in the transaction of the request, so that one refused line undoes the others), building the text and
/// the default of a column with operations (`lower`, `trim`, `default`, a template); and a second route that loops over
/// the rows of a `many` query. The answers count with `listLength` and `concat`/`toText`.
pub fn add_basket_lines(p: &mut Project) {
    let string = || FieldType::String;
    let mut sku = field("sku", string());
    sku.optional = false;
    let mut note = field("note", string());
    note.optional = true;
    let mut lines = msg_field("lines", "OrderLine");
    lines.repeated = true;
    // Absent, the list is empty and the flow refuses it with its own message.
    lines.lenient = true;
    let mut coupon = field("coupon", string());
    coupon.optional = true;
    p.messages.push(api(
        "OrderLine",
        vec![sku, field("qty", FieldType::Int32), note],
    ));
    p.messages.push(api(
        "AddLines",
        vec![field("order_id", string()), lines, coupon],
    ));
    p.messages
        .push(api("OrderRef", vec![field("order_id", string())]));
    p.messages.push(api(
        "AddedLines",
        vec![field("count", FieldType::Int64), field("summary", string())],
    ));

    let mut lnote = Column::new("note", ColumnType::String);
    lnote.nullable = true;
    let mut line_id = Column::new("line_id", ColumnType::String);
    line_id.primary_key = true;
    p.services[0].tables.push(Table::new(
        "basket_lines",
        vec![
            line_id,
            Column::new("order_id", ColumnType::String),
            Column::new("sku", ColumnType::String),
            Column::new("qty", ColumnType::Int32),
            Column::new("label", ColumnType::String),
            lnote,
        ],
    ));

    let invalid_line = Condition::Or {
        conditions: vec![
            Condition::Compare {
                left: path("line.qty"),
                op: CmpOp::Le,
                right: lit(0),
            },
            Condition::Compare {
                left: path("line.qty"),
                op: CmpOp::Gt,
                right: lit(1000),
            },
            Condition::Empty {
                value: call(Func::Trim, vec![path("line.sku")]),
            },
        ],
    };
    let steps = vec![
        Step::Branch {
            id: "l1".into(),
            condition: Condition::Empty {
                value: path("input.lines"),
            },
            then: vec![Step::Fail {
                id: "l2".into(),
                status: 400,
                message: "an order has at least one line".into(),
                code: None,
                params: vec![],
                retry_after: None,
                publish: None,
                metric: None,
            }],
            otherwise: vec![],
            metric: None,
        },
        // A coupon is optional: absent, a fixed word stands for it.
        Step::Let {
            id: "l3".into(),
            name: "coupon".into(),
            value_type: string(),
            optional: false,
            repeated: false,
            mutable: true,
            value: call(
                Func::Upper,
                vec![call(Func::Default, vec![path("input.coupon"), lit("none")])],
            ),
            metric: None,
        },
        // `coupon` is `mutable`: an `assign` step, here in a condition, gives it another value.
        Step::Branch {
            id: "l3a".into(),
            condition: Condition::Empty {
                value: path("coupon"),
            },
            then: vec![Step::Assign {
                id: "l3b".into(),
                name: "coupon".into(),
                value: lit("NONE"),
                metric: None,
            }],
            otherwise: vec![],
            metric: None,
        },
        Step::ForEach {
            id: "l4".into(),
            item: "line".into(),
            list: path("input.lines"),
            steps: vec![
                Step::Branch {
                    id: "l5".into(),
                    condition: invalid_line,
                    then: vec![Step::Fail {
                        id: "l6".into(),
                        status: 400,
                        message: "a line needs a sku and a quantity from 1 to 1000".into(),
                        code: None,
                        params: vec![],
                        retry_after: None,
                        publish: None,
                        metric: None,
                    }],
                    otherwise: vec![],
                    metric: None,
                },
                Step::Sql {
                    found_bind: None,
                    lock: None,
                    id: "l7".into(),
                    op: SqlOp::Insert,
                    table: "basket_lines".into(),
                    bind: None,
                    columns: vec![],
                    many: false,
                    into: None,
                    conditions: vec![],
                    values: vec![
                        set("line_id", new_uuid()),
                        set("order_id", path("input.order_id")),
                        set(
                            "sku",
                            call(Func::Lower, vec![call(Func::Trim, vec![path("line.sku")])]),
                        ),
                        set("qty", path("line.qty")),
                        set("label", template("{input.order_id}/{line.sku} ({coupon})")),
                        set(
                            "note",
                            call(Func::Default, vec![path("line.note"), lit("-")]),
                        ),
                    ],
                    order_by: None,
                    descending: false,
                    limit: None,
                    missing: None,
                    joins: vec![],
                    column_as: Default::default(),
                    then_by: vec![],
                    order_from: None,
                    limit_from: None,
                    offset: None,
                    cursor: vec![],
                    total_bind: None,
                    filter: None,
                    more_bind: None,
                    last_bind: None,
                    conflict: vec![],
                    computed: vec![],
                    aggregates: vec![],
                    children: vec![],
                    group_by: vec![],
                    measures: vec![],
                    dictionary: false,
                    on_conflict: vec![],
                    metric: None,
                },
            ],
            metric: None,
        },
        Step::Respond {
            id: "l8".into(),
            fields: vec![
                set("count", call(Func::ListLength, vec![path("input.lines")])),
                set(
                    "summary",
                    call(
                        Func::Concat,
                        vec![
                            lit("added "),
                            call(
                                Func::ToText,
                                vec![call(Func::ListLength, vec![path("input.lines")])],
                            ),
                            lit(" lines"),
                        ],
                    ),
                ),
            ],
            status: None,
            cookies: vec![],
            headers: vec![],
            metric: None,
        },
    ];
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "add_lines".into(),
        method: HttpMethod::Post,
        path: "/orders/{order_id}/lines".into(),
        request: "AddLines".into(),
        response: "AddedLines".into(),
        status: 200,
        steps,
    });

    let steps = vec![
        Step::Sql {
            found_bind: None,
            lock: None,
            id: "l9".into(),
            op: SqlOp::Select,
            table: "basket_lines".into(),
            bind: Some("found".into()),
            columns: vec!["sku".into(), "qty".into(), "note".into()],
            many: true,
            into: Some("OrderLine".into()),
            conditions: vec![SqlCondition {
                or: Vec::new(),
                ignore_accents: false,
                optional: false,
                column: "order_id".into(),
                op: CmpOp::Eq,
                value: path("input.order_id"),
                test: SqlTest::Compare,
            }],
            values: vec![],
            order_by: Some("sku".into()),
            descending: false,
            limit: None,
            missing: None,
            joins: vec![],
            column_as: Default::default(),
            then_by: vec![],
            order_from: None,
            limit_from: None,
            offset: None,
            cursor: vec![],
            total_bind: None,
            filter: None,
            more_bind: None,
            last_bind: None,
            conflict: vec![],
            computed: vec![],
            aggregates: vec![],
            children: vec![],
            group_by: vec![],
            measures: vec![],
            dictionary: false,
            on_conflict: vec![],
            metric: None,
        },
        Step::ForEach {
            id: "l10".into(),
            item: "row".into(),
            list: path("found"),
            steps: vec![Step::Branch {
                id: "l11".into(),
                condition: Condition::Present {
                    value: path("row.note"),
                },
                then: vec![Step::Log {
                    id: "l12".into(),
                    level: LogLevel::Info,
                    message: "line {row.sku} x {row.qty} has a note".into(),
                    metric: None,
                }],
                otherwise: vec![Step::Log {
                    id: "l13".into(),
                    level: LogLevel::Info,
                    message: "line {row.sku} x {row.qty}".into(),
                    metric: None,
                }],
                metric: None,
            }],
            metric: None,
        },
        Step::Respond {
            id: "l14".into(),
            fields: vec![
                set("count", call(Func::ListLength, vec![path("found")])),
                set("summary", template("lines of {input.order_id}")),
            ],
            status: None,
            cookies: vec![],
            headers: vec![],
            metric: None,
        },
    ];
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "get_lines".into(),
        method: HttpMethod::Get,
        path: "/orders/{order_id}/lines".into(),
        request: "OrderRef".into(),
        response: "AddedLines".into(),
        status: 200,
        steps,
    });
}

/// Adds to the first service, on top of [`add_basket_lines`], the CSV form of its two routes: the lines of an order are
/// read from a CSV file (`POST .../lines/import`, the steps of `add_lines`: each line checked, then inserted, all in
/// one transaction) and written as one (`GET .../lines/export`, `text/csv`, columns `sku,qty,note`).
pub fn add_csv_lines(p: &mut Project) {
    let mut lines = msg_field("lines", "OrderLine");
    lines.repeated = true;
    p.messages.push(api("LinesFile", vec![lines]));

    let add = p.services[0]
        .routes
        .iter()
        .find(|r| r.name == "add_lines")
        .expect("add_basket_lines comes first")
        .clone();
    let mut get = p.services[0]
        .routes
        .iter()
        .find(|r| r.name == "get_lines")
        .expect("add_basket_lines comes first")
        .clone();
    // The rows of the query are the answer itself.
    if let Some(Step::Respond { fields, .. }) = get.steps.last_mut() {
        *fields = vec![set("lines", path("found"))];
    }
    p.services[0].routes.push(Route {
        name: "import_lines".into(),
        path: "/orders/{order_id}/lines/import".into(),
        body_format: BodyFormat::Csv,
        ..add.clone()
    });
    // The same import that keeps the valid lines: the refused ones come back in `rejected`.
    let mut rejected = msg_field("rejected", "CsvRejected");
    rejected.repeated = true;
    p.messages.push(api(
        "CsvRejected",
        vec![
            field("line", FieldType::Int32),
            field("column", FieldType::String),
            field("message", FieldType::String),
        ],
    ));
    p.messages.push(api(
        "ImportedLines",
        vec![
            field("count", FieldType::Int64),
            field("summary", FieldType::String),
            rejected,
        ],
    ));
    p.services[0].routes.push(Route {
        name: "import_lines_partial".into(),
        path: "/orders/{order_id}/lines/import-partial".into(),
        response: "ImportedLines".into(),
        body_format: BodyFormat::Csv,
        csv_mode: CsvMode::Partial,
        ..add
    });
    p.services[0].routes.push(Route {
        name: "export_lines".into(),
        path: "/orders/{order_id}/lines/export".into(),
        response: "LinesFile".into(),
        response_format: BodyFormat::Csv,
        ..get
    });
}

/// Adds to the first service a receipt route that uses what the HTTP API carries beyond text and numbers: a
/// `timestamp` (RFC 3339 in JSON) and `bytes` (base64), a field that may be left out (`lenient`: it takes its default
/// instead of a 400), and free response headers whose values come from the flow.
pub fn add_receipts(p: &mut Project) {
    // The services also answer `GET /openapi.json` with the document of their routes.
    p.openapi.serve = true;
    let mut note = field("note", FieldType::String);
    note.lenient = true;
    note.rules = vec![Rule::Length { min: 0, max: 200 }];
    p.messages.push(api(
        "ReceiptBody",
        vec![
            field("order_id", FieldType::String),
            field("issued_at", FieldType::Timestamp),
            field("stamp", FieldType::Bytes),
            note,
        ],
    ));
    p.messages.push(api(
        "ReceiptView",
        vec![
            field("order_id", FieldType::String),
            field("issued_at", FieldType::Timestamp),
            field("stamp", FieldType::Bytes),
        ],
    ));
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "put_receipt".into(),
        method: HttpMethod::Put,
        path: "/orders/{order_id}/receipt".into(),
        request: "ReceiptBody".into(),
        response: "ReceiptView".into(),
        status: 200,
        steps: vec![Step::Respond {
            id: "rc1".into(),
            fields: vec![
                set("order_id", path("input.order_id")),
                set("issued_at", path("input.issued_at")),
                set("stamp", path("input.stamp")),
            ],
            status: None,
            cookies: vec![],
            // The browser must not keep a receipt, and the client learns where it lives.
            headers: vec![
                ResponseHeader {
                    name: "Cache-Control".into(),
                    value: lit("no-store"),
                },
                ResponseHeader {
                    name: "X-Order-Id".into(),
                    value: path("input.order_id"),
                },
                // A text with a value in it: the new expressions go where a response header takes a value.
                ResponseHeader {
                    name: "X-Receipt-Ref".into(),
                    value: template("receipt-{input.order_id}"),
                },
            ],
            metric: None,
        }],
    });
}

/// Adds to the first service a route that builds the PDF of an invoice from what it is sent, block after block: the logo
/// when there is one, the title, the seller and the buyer side by side, the table of the lines (its header repeated on
/// every page), the totals with the amount to pay in bold, the legal mentions at the foot of every page. The amounts are
/// whole cents, written `1 234,50 €`. The file is answered in base64; `objectPut` would store it the same way.
pub fn add_invoice_pdf(p: &mut Project) {
    let string = || FieldType::String;
    let cents = || FieldType::Int64;
    p.messages.push(api(
        "InvoicePdfLine",
        vec![
            field("label", string()),
            field("quantity", FieldType::Int32),
            field("unit_cents", cents()),
            field("total_cents", cents()),
        ],
    ));
    let mut lines = msg_field("lines", "InvoicePdfLine");
    lines.repeated = true;
    // A PNG or a JPEG in base64; left out, the invoice has no logo.
    let mut logo = field("logo", string());
    logo.lenient = true;
    p.messages.push(api(
        "InvoicePdfBody",
        vec![
            field("number", string()),
            field("issued_on", string()),
            field("seller", string()),
            field("buyer", string()),
            lines,
            field("total_excl_cents", cents()),
            field("vat_cents", cents()),
            field("total_cents", cents()),
            logo,
        ],
    ));
    p.messages.push(api(
        "InvoicePdfFile",
        vec![
            field("file_name", string()),
            field("content_type", string()),
            field("pdf", string()),
        ],
    ));
    // `1 234,50 €`: the amount and its currency held together by a no-break space.
    let euros = |cents: &str| {
        call(
            Func::Concat,
            vec![
                call(Func::FormatCents, vec![path(cents), lit("fr")]),
                lit("\u{a0}€"),
            ],
        )
    };
    let space = |id: &str, height_mm: u32| Step::PdfSeparator {
        id: id.into(),
        doc: "doc".into(),
        kind: PdfSeparatorKind::Space,
        height_mm,
        metric: None,
    };
    let column = |header: &str, value: Expr, align: PdfAlign, weight: u32| PdfColumn {
        header: header.into(),
        value,
        align,
        weight,
    };
    p.services[0].routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "invoice_pdf".into(),
        method: HttpMethod::Post,
        path: "/invoices/pdf".into(),
        request: "InvoicePdfBody".into(),
        response: "InvoicePdfFile".into(),
        status: 200,
        steps: vec![
            Step::PdfDocument {
                id: "pd1".into(),
                bind: "doc".into(),
                format: PdfFormat::A4,
                landscape: false,
                margin_mm: 18,
                title: Some(template("Facture {input.number}")),
                footer: Some(lit(
                    "Exemple SAS au capital de 10 000 € · SIRET 123 456 789 00012 · TVA FR12 123456789\nPénalités de retard : trois fois le taux d’intérêt légal. Indemnité forfaitaire de recouvrement : 40 €.",
                )),
                page_numbers: true,
                concurrency_group: None,
                max_concurrent: None,
                metric: None,
            },
            Step::Branch {
                id: "pd2".into(),
                condition: Condition::Not {
                    condition: Box::new(Condition::Empty {
                        value: path("input.logo"),
                    }),
                },
                then: vec![
                    Step::PdfImage {
                        id: "pd3".into(),
                        doc: "doc".into(),
                        image: path("input.logo"),
                        width_mm: 35,
                        align: PdfAlign::Left,
                        metric: None,
                    },
                    space("pd4", 4),
                ],
                otherwise: vec![],
                metric: None,
            },
            Step::PdfText {
                id: "pd5".into(),
                doc: "doc".into(),
                text: lit("FACTURE"),
                size: 20,
                bold: true,
                italic: false,
                align: PdfAlign::Right,
                color: Some("#1a3c6e".into()),
                metric: None,
            },
            Step::PdfText {
                id: "pd6".into(),
                doc: "doc".into(),
                text: template("N° {input.number} du {input.issued_on}"),
                size: 10,
                bold: false,
                italic: false,
                align: PdfAlign::Right,
                color: None,
                metric: None,
            },
            space("pd7", 8),
            Step::PdfColumns {
                id: "pd8".into(),
                doc: "doc".into(),
                left: path("input.seller"),
                right: path("input.buyer"),
                right_align: PdfAlign::Left,
                size: 10,
                bold: false,
                metric: None,
            },
            space("pd9", 8),
            Step::PdfTable {
                id: "pd10".into(),
                doc: "doc".into(),
                rows: path("input.lines"),
                item: "line".into(),
                columns: vec![
                    column("Désignation", path("line.label"), PdfAlign::Left, 5),
                    column("Qté", path("line.quantity"), PdfAlign::Right, 1),
                    column("PU HT", euros("line.unit_cents"), PdfAlign::Right, 2),
                    column("Total HT", euros("line.total_cents"), PdfAlign::Right, 2),
                ],
                size: 9,
                metric: None,
            },
            space("pd11", 6),
            Step::PdfFields {
                id: "pd12".into(),
                doc: "doc".into(),
                lines: vec![
                    set("Total HT", euros("input.total_excl_cents")),
                    set("TVA 20 %", euros("input.vat_cents")),
                    set("Total TTC", euros("input.total_cents")),
                ],
                align: PdfAlign::Right,
                width_mm: 70,
                bold_last: true,
                size: 10,
                metric: None,
            },
            Step::PdfSeparator {
                id: "pd13".into(),
                doc: "doc".into(),
                kind: PdfSeparatorKind::Line,
                height_mm: 8,
                metric: None,
            },
            Step::PdfText {
                id: "pd14".into(),
                doc: "doc".into(),
                text: lit("Conditions de paiement : 30 jours fin de mois, par virement."),
                size: 9,
                bold: false,
                italic: true,
                align: PdfAlign::Left,
                color: None,
                metric: None,
            },
            Step::PdfRender {
                id: "pd15".into(),
                doc: "doc".into(),
                bind: "pdf".into(),
                metric: None,
            },
            Step::Respond {
                id: "pd16".into(),
                fields: vec![
                    set("file_name", template("facture-{input.number}.pdf")),
                    set("content_type", lit("application/pdf")),
                    set("pdf", path("pdf")),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Adds to the first service two calls to external APIs, with no code: Stripe "create a PaymentIntent" (a form body,
/// the secret key as a bearer token, the order as the idempotency key so that a replay charges once) and Twilio "send an
/// SMS" (basic authentication with the account SID and the auth token, a form body, the status read to decide).
/// `STRIPE_API_URL` is `https://api.stripe.com`; `TWILIO_API_URL` carries the account in its path
/// (`https://api.twilio.com/2010-04-01/Accounts/AC…`).
pub fn add_http_calls(p: &mut Project) {
    let string = || FieldType::String;
    p.messages.push(api(
        "PaymentIntentRequest",
        vec![
            field("order_id", string()),
            field("amount", FieldType::Int64),
            field("currency", string()),
        ],
    ));
    p.messages.push(api(
        "StripePaymentIntent",
        vec![
            field("id", string()),
            field("status", string()),
            field("client_secret", string()),
        ],
    ));
    p.messages.push(api(
        "PaymentIntentView",
        vec![
            field("payment_id", string()),
            field("client_secret", string()),
        ],
    ));
    p.messages.push(api(
        "SmsRequest",
        vec![field("to", string()), field("text", string())],
    ));
    p.messages.push(api(
        "TwilioMessage",
        vec![field("sid", string()), field("status", string())],
    ));
    p.messages.push(api("SmsAck", vec![field("sid", string())]));
    let routes = &mut p.services[0].routes;
    routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "create_payment_intent".into(),
        method: HttpMethod::Post,
        path: "/payments/intents".into(),
        request: "PaymentIntentRequest".into(),
        response: "PaymentIntentView".into(),
        status: 201,
        steps: vec![
            Step::HttpCall {
                id: "i1".into(),
                method: HttpMethod::Post,
                base_url_env: "STRIPE_API_URL".into(),
                service: None,
                path: "/v1/payment_intents".into(),
                query: vec![],
                headers: vec![],
                auth: Some(HttpAuthKind::Bearer),
                auth_env: Some("STRIPE_SECRET_KEY".into()),
                auth_password_env: None,
                auth_header: None,
                body: vec![
                    set("amount", path("input.amount")),
                    set("currency", path("input.currency")),
                    set("metadata[order_id]", path("input.order_id")),
                ],
                body_format: HttpBodyFormat::Form,
                timeout_secs: 10,
                retries: 2,
                idempotency_key: Some(path("input.order_id")),
                response: Some("StripePaymentIntent".into()),
                bind: Some("intent".into()),
                status_bind: None,
                on_error: HttpOnError::Fail,
                error_status: 502,
                error_message: "the payment provider did not accept the payment".into(),
                // Five failures in thirty seconds cut the calls for thirty seconds; twenty payments at a time at most.
                circuit: Some(CircuitConfig::default()),
                max_concurrent: Some(20),
                metric: None,
            },
            Step::Respond {
                id: "i2".into(),
                fields: vec![
                    set("payment_id", path("intent.id")),
                    set("client_secret", path("intent.client_secret")),
                ],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
    routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "send_sms".into(),
        method: HttpMethod::Post,
        path: "/sms".into(),
        request: "SmsRequest".into(),
        response: "SmsAck".into(),
        status: 201,
        steps: vec![
            Step::HttpCall {
                id: "s1".into(),
                method: HttpMethod::Post,
                base_url_env: "TWILIO_API_URL".into(),
                service: None,
                path: "/Messages.json".into(),
                query: vec![],
                headers: vec![],
                auth: Some(HttpAuthKind::Basic),
                auth_env: Some("TWILIO_ACCOUNT_SID".into()),
                auth_password_env: Some("TWILIO_AUTH_TOKEN".into()),
                auth_header: None,
                body: vec![
                    set("To", path("input.to")),
                    set("From", lit("+15005550006")),
                    set("Body", path("input.text")),
                ],
                body_format: HttpBodyFormat::Form,
                timeout_secs: 10,
                // A message sent twice is two messages: no idempotency key here, so no retry.
                retries: 0,
                idempotency_key: None,
                response: Some("TwilioMessage".into()),
                bind: Some("message".into()),
                status_bind: Some("sms_status".into()),
                on_error: HttpOnError::Continue,
                error_status: 502,
                error_message: "the SMS provider did not answer correctly".into(),
                // An open circuit is a call nobody answered (status 0): the branch below answers a 502 at once.
                circuit: Some(CircuitConfig {
                    failures: 3,
                    window_secs: 60,
                    open_secs: 20,
                }),
                max_concurrent: None,
                metric: None,
            },
            Step::Branch {
                id: "s2".into(),
                condition: Condition::Compare {
                    left: path("sms_status"),
                    op: CmpOp::Eq,
                    right: lit(201),
                },
                then: vec![Step::Respond {
                    id: "s3".into(),
                    fields: vec![set("sid", path("message.sid"))],
                    status: None,
                    cookies: vec![],
                    headers: vec![],
                    metric: None,
                }],
                otherwise: vec![Step::Fail {
                    id: "s4".into(),
                    status: 502,
                    message: "the SMS provider refused the message".into(),
                    code: None,
                    params: vec![],
                    retry_after: None,
                    publish: None,
                    metric: None,
                }],
                metric: None,
            },
        ],
    });
}

/// An audit event for the `onFail` of a check: the refusal is published (and committed) before it is answered.
fn audit_on_fail(code: &str) -> Option<OnFail> {
    Some(OnFail {
        publish: Some(FailPublish {
            topic: "orders.created".into(),
            payload: vec![set("order_id", lit("refused"))],
        }),
        fail: Some(FailAs {
            status: 401,
            message: "refused".into(),
            code: Some(code.into()),
        }),
    })
}

/// Adds to a project that has `add_signup`, `add_login`, `add_jwt`, `add_avatars` and `add_invoice_pdf` what keeps a service
/// standing under load and its keys inside the stack:
/// * the argon2 steps share four places (`concurrencyGroup: argon2`): a burst of logins hashes four passwords at a time and
///   the others wait; the estimator, the PDF documents and the objects read or written have places of their own;
/// * the route of the JWKS is internal: the other services fetch it, the proxy does not serve it;
/// * the first service publishes its keys on a topic, and the second one checks the tokens of a route with the keys it read
///   there, without calling anyone.
pub fn add_shared_keys(p: &mut Project) {
    for svc in &mut p.services {
        let lists = svc
            .routes
            .iter_mut()
            .map(|r| &mut r.steps)
            .chain(svc.rpcs.iter_mut().map(|r| &mut r.steps))
            .chain(svc.consumers.iter_mut().map(|c| &mut c.steps))
            .chain(svc.jobs.iter_mut().map(|j| &mut j.steps));
        for steps in lists {
            limit_steps(steps);
        }
    }
    for route in &mut p.services[0].routes {
        if route.path == "/.well-known/jwks.json" {
            route.internal = true;
        }
    }
    let signer = p.services[0].name.clone();
    let topic = p
        .publish_jwks(&signer, vec!["JWT_SIGNING_KEY".into()])
        .unwrap_or_default();
    // Another service checks the tokens the first one signs, with the keys of the topic.
    let string = || FieldType::String;
    let mut token = field("token", string());
    token.lenient = true;
    token.source = Some(RequestSource::Header {
        name: "Authorization".into(),
    });
    p.messages.push(api("PayerRequest", vec![token]));
    p.messages
        .push(api("PayerView", vec![field("sub", string())]));
    if p.message("AccessClaims").is_none() {
        p.messages
            .push(api("AccessClaims", vec![field("sub", string())]));
    }
    let top = p
        .services
        .iter()
        .flat_map(|s| [Some(s.port), s.http_port])
        .flatten()
        .filter(|port| (8080..9000).contains(port))
        .max()
        .unwrap_or(8080);
    let issuer = crate::names::snake(&signer);
    let verifier = &mut p.services[1];
    verifier.http_port.get_or_insert(top + 1);
    verifier.routes.push(Route {
        response_format: Default::default(),
        body_format: Default::default(),
        csv_mode: Default::default(),
        internal: false,
        name: "payer".into(),
        method: HttpMethod::Get,
        path: "/payments/me".into(),
        request: "PayerRequest".into(),
        response: "PayerView".into(),
        status: 200,
        steps: vec![
            Step::VerifyJwt {
                id: "sk1".into(),
                token: path("input.token"),
                bearer: true,
                source: JwksSource::Topic { topic },
                issuer,
                schema: "AccessClaims".into(),
                bind: "claims".into(),
                other_issuer: None,
                metric: None,
            },
            Step::Respond {
                id: "sk2".into(),
                fields: vec![set("sub", path("claims.sub"))],
                status: None,
                cookies: vec![],
                headers: vec![],
                metric: None,
            },
        ],
    });
}

/// Gives every heavy step of `steps` (nested ones included) its places: see [`add_shared_keys`].
fn limit_steps(steps: &mut [Step]) {
    for step in steps {
        match step {
            Step::HashPassword {
                max_concurrent,
                concurrency_group,
                ..
            }
            | Step::VerifyPassword {
                max_concurrent,
                concurrency_group,
                ..
            } => {
                *max_concurrent = Some(4);
                *concurrency_group = Some("argon2".into());
            }
            Step::PasswordStrength { max_concurrent, .. } => *max_concurrent = Some(8),
            Step::PdfDocument { max_concurrent, .. } => *max_concurrent = Some(2),
            Step::ObjectPut {
                max_concurrent,
                concurrency_group,
                ..
            }
            | Step::ObjectGet {
                max_concurrent,
                concurrency_group,
                ..
            } => {
                *max_concurrent = Some(6);
                *concurrency_group = Some("objects".into());
            }
            Step::Branch {
                then, otherwise, ..
            } => {
                limit_steps(then);
                limit_steps(otherwise);
            }
            Step::ForEach { steps, .. } => limit_steps(steps),
            _ => {}
        }
    }
}
