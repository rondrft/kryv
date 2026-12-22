//! What an account may keep on a synchronization server. Nothing here limits the local vault: anyone
//! can change this program, so only the server can hold a limit, and this is how a client learns
//! what the server will accept before asking.

/// How many of something, or for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// As many as the user wants.
    Unlimited,
    /// This many at most.
    AtMost(u32),
}

impl Limit {
    /// Whether one more fits when there are already `used`.
    pub fn has_room(self, used: usize) -> bool {
        match self {
            Self::Unlimited => true,
            Self::AtMost(most) => used < usize::try_from(most).unwrap_or(usize::MAX),
        }
    }

    /// How many are over the limit, which happens when an account moves to a smaller plan.
    pub fn excess(self, used: usize) -> usize {
        match self {
            Self::Unlimited => 0,
            Self::AtMost(most) => used.saturating_sub(usize::try_from(most).unwrap_or(usize::MAX)),
        }
    }
}

/// What the user has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// No account: everything is on this computer.
    Local,
    /// An account without a subscription.
    Free,
    /// An account with one.
    Paid,
}

/// What a plan includes. The server decides it, so a client never works it out from the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entitlements {
    /// The plan, only to show it.
    pub plan: Plan,
    /// Projects that the server keeps.
    pub projects: Limit,
    /// Devices that can synchronize.
    pub devices: Limit,
    /// Days that the server keeps the previous values of a variable.
    pub history_days: Limit,
}

/// Without an account there is no server that could limit anything.
impl Default for Entitlements {
    fn default() -> Self {
        Self {
            plan: Plan::Local,
            projects: Limit::Unlimited,
            devices: Limit::Unlimited,
            history_days: Limit::Unlimited,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_vault_has_no_limits() {
        let local = Entitlements::default();
        assert_eq!(local.plan, Plan::Local);
        for limit in [local.projects, local.devices, local.history_days] {
            assert!(limit.has_room(usize::MAX));
            assert_eq!(limit.excess(usize::MAX), 0);
        }
    }

    #[test]
    fn a_limit_counts_what_there_is_already() {
        let limit = Limit::AtMost(5);
        assert!(limit.has_room(4));
        assert!(!limit.has_room(5));
        assert!(!limit.has_room(9));
        assert_eq!([3, 5, 9].map(|used| limit.excess(used)), [0, 0, 4]);
        assert!(!Limit::AtMost(0).has_room(0));
    }
}
