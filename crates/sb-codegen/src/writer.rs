//! Tiny indenting writer used to emit readable code.

#[derive(Default)]
pub struct Code {
    buf: String,
    level: usize,
    /// Whether the handler being written has opened its transaction at this point of its code (see `service::steps`).
    pub tx_open: bool,
    /// Whether the handler being written has queued an event at this point of its code: its commits then wake the relay.
    pub publishes: bool,
    /// Whether the handler being written only reads the database: it then takes no `write_place`.
    pub reads_only: bool,
    /// Whether the handler being written keeps in the cache what it read after a miss: it then remembers its reads.
    pub cache_reads: bool,
    /// Whether the handler being written writes on some of its paths only: it starts as a read, and takes its `write_place`
    /// at the first step that writes.
    pub late_place: bool,
    /// Whether the handler being written surely holds its `write_place` at this point of its code.
    pub placed: bool,
    /// Whether the transaction the handler being written had opened is given back at this point of its code: it had only read,
    /// and the next step that needs it opens another one in the same variable.
    pub paused: bool,
    /// Whether the handler being written may have written, or locked, at this point of its code: its transaction stays open
    /// from there to its commit.
    pub kept: bool,
    /// Whether the handler being written records its event with its effects (`idempotentOn`).
    pub idempotent: bool,
    /// Whether the handler being written notes in `__changed` what its run leaves behind, the record of its event apart: an
    /// idempotent consumer, one of whose runs at least may leave nothing.
    pub notes_changes: bool,
    /// The name the connection and the commit of the handler being written are measured under (`<name>__tx_begin`,
    /// `<name>__tx_commit`), in a service that measures.
    pub tx_metric: Option<String>,
    /// Whether the step being written is the last thing its handler runs, on its path: an answer is then the value of the
    /// function (`Ok(reply)`), not a `return`.
    pub tail: bool,
    /// The module the queries of the flow being written are kept in (`sql`, `crate::sql::consumers::order_paid`); without
    /// one, a query is written where it runs.
    pub sql_module: Option<String>,
    /// The queries of the flow, in order: the name of each constant and its text.
    pub sql: Vec<(String, String)>,
}

impl Code {
    pub fn new() -> Self {
        Self::default()
    }

    /// The expression a query is read under: its constant in the module of the flow (`sql::SELECT_ORDERS_S2`), kept with its
    /// text for the `sql/` file of the flow. The same text under the same name is kept once; another text gets `_2`, `_3`.
    pub fn sql_ref(&mut self, name: &str, text: &str) -> String {
        let Some(module) = self.sql_module.clone() else {
            return format!("{text:?}");
        };
        let mut unique = name.to_string();
        let mut n = 2;
        loop {
            match self.sql.iter().find(|(k, _)| *k == unique) {
                Some((_, kept)) if kept == text => break,
                Some(_) => {
                    unique = format!("{name}_{n}");
                    n += 1;
                }
                None => {
                    self.sql.push((unique.clone(), text.to_string()));
                    break;
                }
            }
        }
        format!("{module}::{unique}")
    }

    /// Writes one or several lines at the current indentation. Empty lines stay empty.
    pub fn line(&mut self, text: impl AsRef<str>) -> &mut Self {
        for l in text.as_ref().split('\n') {
            if !l.trim().is_empty() {
                for _ in 0..self.level {
                    self.buf.push_str("    ");
                }
                self.buf.push_str(l);
            }
            self.buf.push('\n');
        }
        self
    }

    pub fn blank(&mut self) -> &mut Self {
        self.buf.push('\n');
        self
    }

    /// Bare `{` block, then indents.
    pub fn block(&mut self) -> &mut Self {
        self.line("{");
        self.level += 1;
        self
    }

    pub fn indent(&mut self) -> &mut Self {
        self.level += 1;
        self
    }

    pub fn dedent(&mut self) -> &mut Self {
        self.level = self.level.saturating_sub(1);
        self
    }

    /// `header {` then indents.
    pub fn open(&mut self, header: impl AsRef<str>) -> &mut Self {
        self.line(format!("{} {{", header.as_ref()));
        self.level += 1;
        self
    }

    /// Dedents then `}` followed by `suffix` (for `} else {` use [`Code::close_open`]).
    pub fn close(&mut self) -> &mut Self {
        self.level = self.level.saturating_sub(1);
        self.line("}")
    }

    pub fn close_with(&mut self, suffix: &str) -> &mut Self {
        self.level = self.level.saturating_sub(1);
        self.line(format!("}}{suffix}"))
    }

    /// `} else {` style transition.
    pub fn close_open(&mut self, header: impl AsRef<str>) -> &mut Self {
        self.level = self.level.saturating_sub(1);
        self.line(format!("}} {} {{", header.as_ref()));
        self.level += 1;
        self
    }

    pub fn finish(self) -> String {
        self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indents_blocks() {
        let mut c = Code::new();
        c.open("fn main()");
        c.line("a;\nb;");
        c.open("if x");
        c.line("c;");
        c.close_open("else");
        c.line("d;");
        c.close();
        c.close();
        assert_eq!(
            c.finish(),
            "fn main() {\n    a;\n    b;\n    if x {\n        c;\n    } else {\n        d;\n    }\n}\n"
        );
    }
}
