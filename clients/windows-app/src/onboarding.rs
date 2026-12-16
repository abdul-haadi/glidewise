//! The first-run flow as a pure state machine, so its gates are tested.
//! Port of the macOS app's `OnboardingFlow` (GlidewiseCore/Onboarding.swift).
//!
//! Three steps on screen (Agent, Permissions, Voice), then an optional
//! practice run. The Agent tab has two pages: pick the agent, then what is
//! sent and to whom. Two pages are gates that Skip never passes:
//! - `Share`: nothing moves past it until the consent covers every company
//!   that would receive data.
//! - `Permissions`: Continue works without every check passing (Windows
//!   settings cannot be forced), but it is always shown, or passed over when
//!   everything is already fine.
//! The only thing that may send a frame (the practice dry run) comes after both.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Agent,
    Share,
    Permissions,
    Voice,
    Practice,
}

pub const STEPS: [Step; 5] = [Step::Agent, Step::Share, Step::Permissions, Step::Voice, Step::Practice];

impl Step {
    pub fn index(self) -> usize {
        STEPS.iter().position(|s| *s == self).unwrap()
    }
    fn after(self) -> Option<Step> {
        STEPS.get(self.index() + 1).copied()
    }
    fn before(self) -> Option<Step> {
        self.index().checked_sub(1).map(|i| STEPS[i])
    }
    /// The tab (1..=3) shown at the top; the practice page has none.
    pub fn tab(self) -> Option<u8> {
        match self {
            Step::Agent | Step::Share => Some(1),
            Step::Permissions => Some(2),
            Step::Voice => Some(3),
            Step::Practice => None,
        }
    }
    pub fn is_gate(self) -> bool {
        matches!(self, Step::Share | Step::Permissions)
    }
}

/// What the app knows right now. Read fresh on every move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Facts {
    /// The accepted consent covers everyone who would receive data now.
    pub consent_covered: bool,
    /// Every check on the permissions page passes.
    pub permissions_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Flow {
    pub step: Step,
    pub seen: Vec<Step>,
    pub finished: bool,
}

impl Default for Flow {
    fn default() -> Self {
        Flow { step: Step::Agent, seen: vec![Step::Agent], finished: false }
    }
}

impl Flow {
    fn saw(&self, s: Step) -> bool {
        self.seen.contains(&s)
    }

    fn go(&mut self, s: Step) {
        self.step = s;
        if !self.saw(s) {
            self.seen.push(s);
        }
    }

    pub fn position(&self) -> String {
        match self.step.tab() {
            Some(t) => format!("Step {t} of 3"),
            None => "Practice, optional".into(),
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.step != Step::Agent && !self.finished
    }

    /// Skip is offered on the agent page (it lands on the disclosure) and on
    /// Voice (it lands on the practice page). Never on a gate.
    pub fn can_skip(&self) -> bool {
        matches!(self.step, Step::Agent | Step::Voice) && !self.finished
    }

    pub fn can_continue(&self, f: Facts) -> bool {
        if self.finished {
            return false;
        }
        match self.step {
            Step::Share => f.consent_covered,
            Step::Practice => self.can_finish(f),
            _ => true,
        }
    }

    /// May anything be sent (a frame, a request to the model)? Only after the
    /// share page was shown and with the consent covering everyone.
    pub fn may_send(&self, f: Facts) -> bool {
        f.consent_covered && self.saw(Step::Share) && self.step > Step::Share
    }

    pub fn can_finish(&self, f: Facts) -> bool {
        f.consent_covered && self.saw(Step::Share) && self.saw(Step::Permissions)
    }

    pub fn can_enter(&self, s: Step, f: Facts) -> bool {
        s <= Step::Share || (f.consent_covered && self.saw(Step::Share))
    }

    /// Continue; on the last page it finishes. Leaving the disclosure with
    /// every check already passing goes straight to Voice.
    pub fn next(&mut self, f: Facts) -> bool {
        if !self.can_continue(f) {
            return false;
        }
        let Some(mut n) = self.step.after() else {
            self.finished = true;
            return true;
        };
        if !self.can_enter(n, f) {
            return false;
        }
        if n == Step::Permissions && f.permissions_ok {
            if !self.saw(Step::Permissions) {
                self.seen.push(Step::Permissions);
            }
            n = Step::Voice;
        }
        self.go(n);
        true
    }

    pub fn back(&mut self) -> bool {
        match (self.can_go_back(), self.step.before()) {
            (true, Some(p)) => {
                self.go(p);
                true
            }
            _ => false,
        }
    }

    /// The next gate, else the practice page. Never past a gate.
    pub fn skip_target(&self) -> Option<Step> {
        if !self.can_skip() {
            return None;
        }
        Some(STEPS.iter().copied().find(|s| *s > self.step && s.is_gate()).unwrap_or(Step::Practice))
    }

    pub fn skip(&mut self, f: Facts) -> bool {
        match self.skip_target() {
            Some(t) if self.can_enter(t, f) => {
                self.go(t);
                true
            }
            _ => false,
        }
    }

    /// Where a first run left off, reached through the same moves and gates
    /// as by hand: without the consent it stops at the disclosure.
    pub fn resume(saved: Option<Step>, f: Facts) -> Flow {
        let mut flow = Flow::default();
        if let Some(target) = saved {
            while flow.step < target && flow.next(f) {}
        }
        flow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO: Facts = Facts { consent_covered: false, permissions_ok: false };
    const YES: Facts = Facts { consent_covered: true, permissions_ok: false };

    #[test]
    fn the_disclosure_is_a_gate() {
        let mut f = Flow::default();
        assert!(f.next(NO));
        assert_eq!(f.step, Step::Share);
        assert!(!f.next(NO), "no consent, no moving on");
        assert!(!f.may_send(YES), "nothing is sent while the disclosure is on screen");
        assert!(f.next(YES));
        assert_eq!(f.step, Step::Permissions);
        assert!(f.may_send(YES));
    }

    #[test]
    fn skip_never_passes_a_gate() {
        let mut f = Flow::default();
        assert_eq!(f.skip_target(), Some(Step::Share));
        assert!(f.skip(NO));
        assert!(!f.can_skip(), "no Skip on the disclosure");
        f.next(YES);
        assert!(!f.can_skip(), "no Skip on permissions");
        f.next(YES);
        assert_eq!(f.step, Step::Voice);
        assert_eq!(f.skip_target(), Some(Step::Practice));
    }

    #[test]
    fn checks_that_pass_skip_the_permissions_page_but_count_as_seen() {
        let mut f = Flow::default();
        f.next(YES);
        f.next(Facts { consent_covered: true, permissions_ok: true });
        assert_eq!(f.step, Step::Voice);
        f.next(YES);
        assert!(f.can_finish(YES));
        assert!(f.next(YES));
        assert!(f.finished);
    }

    #[test]
    fn done_needs_the_consent_and_the_permissions_page() {
        let mut f = Flow::default();
        f.skip(YES);
        f.next(YES);
        f.next(YES);
        f.next(YES);
        assert_eq!(f.step, Step::Practice);
        assert!(!f.can_finish(NO), "consent withdrawn (new company): no Done");
        assert!(f.can_finish(YES));
    }

    #[test]
    fn resume_stops_at_the_disclosure_without_consent() {
        assert_eq!(Flow::resume(Some(Step::Voice), NO).step, Step::Share);
        assert_eq!(Flow::resume(Some(Step::Voice), YES).step, Step::Voice);
        assert_eq!(Flow::resume(None, YES).step, Step::Agent);
        assert_eq!(Flow::resume(Some(Step::Practice), YES).position(), "Practice, optional");
    }
}
