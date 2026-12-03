//! A line-by-line protocol trace for the Console: handshake, authentication and one line
//! per SFTP request. Lines never carry secrets (no passwords, passphrases or key bytes).

use std::sync::Arc;

type Sink = Arc<dyn Fn(String) + Send + Sync>;

/// Where trace lines go; `Trace::default()` drops them without formatting anything.
#[derive(Clone, Default)]
pub struct Trace(Option<Sink>);

impl std::fmt::Debug for Trace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "Trace(on)"
        } else {
            "Trace(off)"
        })
    }
}

impl Trace {
    pub fn new(sink: impl Fn(String) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(sink)))
    }

    pub fn is_on(&self) -> bool {
        self.0.is_some()
    }

    /// Send one line; `line` runs only when somebody listens.
    pub fn emit(&self, line: impl FnOnce() -> String) {
        if let Some(sink) = &self.0 {
            sink(line());
        }
    }
}
