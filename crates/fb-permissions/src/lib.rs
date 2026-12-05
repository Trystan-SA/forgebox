//! Multi-layered permission checker.
//!
//! Every tool invocation passes through [`Checker::check`] before execution.
//! Layers: org policies (admin-defined), then RBAC. Every decision is audited.

use std::sync::Arc;

use chrono::Utc;
use fb_sdk::{AuditEntry, AuditStore};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An org-level permission rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    /// Role this policy applies to (`"*"` for all). Not evaluated yet.
    pub role: String,
    /// Tool name this policy applies to (`"*"` for all).
    pub tool: String,
    /// `"allow"` or `"deny"`.
    pub action: String,
    /// Human-readable explanation.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// Outcome of a permission check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The call may proceed.
    Allow,
    /// The call is refused; `reason` may be empty (a policy without a reason).
    Deny {
        /// Why the call was refused.
        reason: String,
    },
}

impl Decision {
    /// True for [`Decision::Allow`].
    #[must_use]
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow)
    }

    /// The deny reason, or `""` when allowed (Go's `(allowed, reason)` pair).
    #[must_use]
    pub fn reason(&self) -> &str {
        match self {
            Self::Allow => "",
            Self::Deny { reason } => reason,
        }
    }
}

/// Evaluates permissions for tool invocations.
pub struct Checker {
    #[allow(dead_code)] // Go keeps it for the RBAC TODO; not read yet.
    auth_cfg: fb_config::Auth,
    store: Arc<dyn AuditStore>,
    org_policies: Vec<Policy>,
}

impl Checker {
    /// Creates a checker with no org policies.
    #[must_use]
    pub fn new(auth_cfg: fb_config::Auth, store: Arc<dyn AuditStore>) -> Self {
        Self {
            auth_cfg,
            store,
            org_policies: Vec::new(),
        }
    }

    /// Replaces the organization-level policies.
    pub fn set_org_policies(&mut self, policies: Vec<Policy>) {
        self.org_policies = policies;
    }

    /// Decides whether `user_id` may invoke `tool_name`; audits the decision.
    /// `input` is accepted for parity with Go and is not inspected.
    pub async fn check(&self, user_id: &str, tool_name: &str, input: &Value) -> Decision {
        let _ = input;

        // Layer 1: org policies (admin-defined).
        if let Err(reason) = self.check_org_policies(tool_name) {
            self.audit(user_id, tool_name, "deny", &reason).await;
            return Decision::Deny { reason };
        }

        // Layer 2: RBAC.
        if let Err(reason) = Self::check_rbac(user_id) {
            self.audit(user_id, tool_name, "deny", &reason).await;
            return Decision::Deny { reason };
        }

        // Layer 3 (destructive tools need elevated roles) is evaluated by the engine.

        self.audit(user_id, tool_name, "allow", "passed all checks")
            .await;
        Decision::Allow
    }

    fn check_org_policies(&self, tool_name: &str) -> Result<(), String> {
        for p in &self.org_policies {
            if (p.tool == "*" || p.tool == tool_name) && p.action == "deny" {
                return Err(p.reason.clone());
            }
        }
        Ok(())
    }

    fn check_rbac(user_id: &str) -> Result<(), String> {
        // TODO: look up the user's role from the store and check it against
        // tool requirements. For now every authenticated user is allowed.
        if user_id.is_empty() || user_id == "anonymous" {
            return Err("authentication required".to_owned());
        }
        Ok(())
    }

    async fn audit(&self, user_id: &str, tool: &str, decision: &str, reason: &str) {
        let entry = AuditEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            user_id: user_id.to_owned(),
            tool: tool.to_owned(),
            action: "tool_call".to_owned(),
            decision: decision.to_owned(),
            reason: reason.to_owned(),
            ..AuditEntry::default()
        };
        if let Err(error) = self.store.log_audit_entry(&entry).await {
            tracing::warn!(%error, "failed to log audit entry");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use fb_sdk::AuditFilter;
    use serde_json::json;

    use super::*;

    #[derive(Default)]
    struct MockAuditStore {
        entries: Mutex<Vec<AuditEntry>>,
        fail: bool,
    }

    impl MockAuditStore {
        fn entries(&self) -> Vec<AuditEntry> {
            self.entries.lock().map(|e| e.clone()).unwrap_or_default()
        }
    }

    #[async_trait]
    impl AuditStore for MockAuditStore {
        async fn log_audit_entry(&self, entry: &AuditEntry) -> fb_sdk::Result<()> {
            if self.fail {
                return Err(fb_sdk::Error::NotFound("audit down".into()));
            }
            self.entries
                .lock()
                .map_err(|e| fb_sdk::Error::NotFound(e.to_string()))?
                .push(entry.clone());
            Ok(())
        }

        async fn list_audit_entries(&self, _: &AuditFilter) -> fb_sdk::Result<Vec<AuditEntry>> {
            Ok(self.entries())
        }
    }

    fn policy(tool: &str, action: &str, reason: &str) -> Policy {
        Policy {
            tool: tool.into(),
            action: action.into(),
            reason: reason.into(),
            ..Policy::default()
        }
    }

    fn new_checker(policies: Vec<Policy>) -> (Checker, Arc<MockAuditStore>) {
        let store = Arc::new(MockAuditStore::default());
        let mut checker = Checker::new(fb_config::Auth::default(), store.clone());
        checker.set_org_policies(policies);
        (checker, store)
    }

    async fn run(checker: &Checker, user: &str, tool: &str) -> Decision {
        checker.check(user, tool, &json!({})).await
    }

    #[tokio::test]
    async fn check_table() {
        // (name, policies, user, tool, allowed, reason)
        let cases = [
            (
                "allows authenticated user",
                vec![],
                "user-123",
                "bash",
                true,
                "",
            ),
            (
                "denies empty user id",
                vec![],
                "",
                "bash",
                false,
                "authentication required",
            ),
            (
                "denies anonymous user id",
                vec![],
                "anonymous",
                "bash",
                false,
                "authentication required",
            ),
            (
                "org policy denies specific tool",
                vec![policy("bash", "deny", "bash not allowed")],
                "user-123",
                "bash",
                false,
                "bash not allowed",
            ),
            (
                "org policy wildcard denies all tools",
                vec![policy("*", "deny", "all tools blocked")],
                "user-123",
                "file_read",
                false,
                "all tools blocked",
            ),
            (
                "org policy does not deny other tool",
                vec![policy("bash", "deny", "bash not allowed")],
                "user-123",
                "file_read",
                true,
                "",
            ),
            // Branches the Go tests do not reach.
            (
                "org policy deny wins over auth failure",
                vec![policy("bash", "deny", "blocked")],
                "",
                "bash",
                false,
                "blocked",
            ),
            (
                "allow action never grants or denies",
                vec![policy("bash", "allow", "ok")],
                "user-123",
                "bash",
                true,
                "",
            ),
            (
                "action match is case sensitive (Deny is ignored)",
                vec![policy("bash", "Deny", "blocked")],
                "user-123",
                "bash",
                true,
                "",
            ),
            (
                "deny policy without reason yields empty reason",
                vec![policy("bash", "deny", "")],
                "user-123",
                "bash",
                false,
                "",
            ),
            (
                "role is not evaluated",
                vec![Policy {
                    role: "admin".into(),
                    ..policy("bash", "deny", "r")
                }],
                "user-123",
                "bash",
                false,
                "r",
            ),
            (
                "first matching deny wins",
                vec![
                    policy("bash", "deny", "first"),
                    policy("*", "deny", "second"),
                ],
                "user-123",
                "bash",
                false,
                "first",
            ),
            (
                "anonymous match is case sensitive",
                vec![],
                "Anonymous",
                "bash",
                true,
                "",
            ),
            (
                "whitespace user id is authenticated",
                vec![],
                " ",
                "bash",
                true,
                "",
            ),
        ];
        for (name, policies, user, tool, allowed, reason) in cases {
            let (checker, _) = new_checker(policies);
            let got = run(&checker, user, tool).await;
            assert_eq!(got.is_allowed(), allowed, "{name}");
            assert_eq!(got.reason(), reason, "{name}");
        }
    }

    #[tokio::test]
    async fn audits_allow_decision() {
        let (checker, store) = new_checker(vec![]);
        run(&checker, "user-123", "bash").await;
        let entries = store.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].decision, "allow");
        assert_eq!(entries[0].user_id, "user-123");
        assert_eq!(entries[0].tool, "bash");
        assert!(!entries[0].id.is_empty());
        assert_eq!(entries[0].action, "tool_call");
        assert_eq!(entries[0].reason, "passed all checks");
    }

    #[tokio::test]
    async fn audits_deny_decision() {
        let (checker, store) = new_checker(vec![policy("bash", "deny", "blocked")]);
        run(&checker, "user-123", "bash").await;
        let entries = store.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].decision, "deny");
        assert_eq!(entries[0].reason, "blocked");
    }

    #[tokio::test]
    async fn audits_rbac_deny() {
        let (checker, store) = new_checker(vec![]);
        run(&checker, "", "bash").await;
        let entries = store.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].decision, "deny");
        assert_eq!(entries[0].reason, "authentication required");
    }

    #[tokio::test]
    async fn audit_failure_does_not_change_decision() {
        let store = Arc::new(MockAuditStore {
            fail: true,
            ..MockAuditStore::default()
        });
        let mut checker = Checker::new(fb_config::Auth::default(), store);
        assert!(run(&checker, "user-123", "bash").await.is_allowed());
        checker.set_org_policies(vec![policy("bash", "deny", "no")]);
        assert!(!run(&checker, "user-123", "bash").await.is_allowed());
    }

    #[tokio::test]
    async fn set_org_policies_replaces_existing() {
        let (mut checker, _) = new_checker(vec![policy("bash", "deny", "initial")]);
        checker.set_org_policies(vec![]);
        assert!(run(&checker, "user-123", "bash").await.is_allowed());
    }

    #[test]
    fn policy_wire_format() {
        let p: Policy =
            serde_json::from_str(r#"{"tool":"bash","action":"deny"}"#).unwrap_or_default();
        assert_eq!(p, policy("bash", "deny", ""));
        let out = serde_json::to_string(&p).unwrap_or_default();
        assert_eq!(out, r#"{"role":"","tool":"bash","action":"deny"}"#);
    }
}
