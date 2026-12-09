//! Keeping the computer awake while a call runs (Rune's [`rune::KeepAwakeGuard`]): the display
//! too while it has video, the system alone otherwise, so a voice call isn't cut by idle sleep
//! while the screen may still lock. The hold goes with the call.

use rune::{KeepAwakeGuard, KeepAwakeScope};

/// The hold the app has, and what was asked; headless, only what was asked.
#[derive(Debug, Default)]
pub struct Awake {
    /// What the app asked for last.
    wanted: Option<KeepAwakeScope>,
    /// The system's hold, when it gave one: none headless.
    guard: Option<KeepAwakeGuard>,
}

impl Awake {
    /// Holds the computer awake at `scope` (`None` lets it sleep again); `native` asks the
    /// system, else it is only kept. Nothing changes while the scope stays the same.
    pub fn keep(&mut self, scope: Option<KeepAwakeScope>, native: bool) {
        if self.wanted == scope {
            return;
        }
        self.wanted = scope;
        // The new hold before the old one goes, so a call switching to video never sleeps
        // between them.
        let held = match scope.filter(|_| native) {
            Some(scope) => KeepAwakeGuard::acquire(scope, crate::i18n::t!("call.keep_awake"))
                .inspect_err(|error| eprintln!("better-matrix: could not keep the computer awake: {error}"))
                .ok(),
            None => None,
        };
        self.guard = held;
    }

    /// What the app asked for last.
    #[cfg(test)]
    pub fn wanted(&self) -> Option<KeepAwakeScope> {
        self.wanted
    }
}
