//! What the service is asked for, and when: as long as somebody looks at a page where it is shown, and has not turned it off
//! (SPEC-ADAPTATIONS.md C20). With nobody listening the service hears nothing and ends by itself.

use std::sync::Arc;

use super::{Letter, Shell};
use crate::flows::speed::Now;
use crate::source::Shown;
use crate::{facts, flows};

#[derive(Default)]
pub(super) struct Served {
    flows: Option<flows::client::Listening>,
    facts: Option<facts::client::Listening>,
}

impl Served {
    /// None when nobody listens.
    pub fn speeds(&self) -> Option<Shown<Arc<Now>>> {
        self.flows.as_ref().map(flows::client::Listening::now)
    }
}

impl Shell {
    pub(super) fn begin_or_end_served(&mut self) {
        let is_looking =
            self.is_looking() || self.is_looking_at_links() || self.is_looking_at_programs();
        // What the tests find is not to depend on the computer, and the trial shows what was made up, unless it is for that.
        let is_real = cfg!(not(any(test, feature = "trial")));
        #[cfg(all(feature = "trial", not(test)))]
        let is_real = is_real || crate::trial::wants("heat-real");
        if !(is_real && is_looking && self.is_reading_as_administrator()) {
            self.served = Served::default();
            return;
        }
        let mail = self.mail.clone();
        let wake = move || mail.send(Letter::Links);
        self.served
            .flows
            .get_or_insert_with(|| flows::client::Listening::begin(wake));
        self.served
            .facts
            .get_or_insert_with(facts::client::Listening::begin);
    }
}
