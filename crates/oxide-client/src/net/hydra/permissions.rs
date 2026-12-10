//! The permission nodes a Hydra server sends this player: the ones that start with `oxide`,
//! such as `oxide.staff.flight`, in the order PermissionsEx checks them.
//!
//! PermissionsEx answers a check with the first node that matches the permission. A node with a
//! leading `-` denies it, and `*` in a node stands for any run of characters (`oxide.staff.*`).
//! This mirrors `PermissionEntity.isMatches` in PermissionsEx 1.13, so the client and the
//! server's own plugins agree on what a player may do.

/// This player's `oxide` permission nodes. Empty until the server sends them, which denies
/// everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    nodes: Vec<String>,
}

impl Permissions {
    pub fn new(nodes: Vec<String>) -> Self {
        Self { nodes }
    }

    /// Whether the player holds `permission`, e.g. `oxide.staff.flight`.
    pub fn has(&self, permission: &str) -> bool {
        self.nodes
            .iter()
            .find(|node| matches(node.strip_prefix('-').unwrap_or(node), permission))
            .is_some_and(|node| !node.starts_with('-'))
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn nodes(&self) -> &[String] {
        &self.nodes
    }
}

/// Whether the node `expression` (without its dash) covers `permission`.
fn matches(expression: &str, permission: &str) -> bool {
    glob(expression.as_bytes(), permission.as_bytes())
        // PermissionsEx: `oxide.staff.*` also covers `oxide.staff` itself.
        || expression
            .strip_suffix(".*")
            .is_some_and(|parent| glob(parent.as_bytes(), permission.as_bytes()))
}

/// `*` matches any run of bytes, everything else itself.
fn glob(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some((b'*', rest)) => (0..=text.len()).any(|skip| glob(rest, &text[skip..])),
        Some((byte, rest)) => text.first() == Some(byte) && glob(rest, &text[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn permissions(nodes: &[&str]) -> Permissions {
        Permissions::new(nodes.iter().map(|node| (*node).to_owned()).collect())
    }

    #[test]
    fn nodes_are_exact_and_fail_closed() {
        assert!(!Permissions::default().has("oxide.staff.flight"));
        let staff = permissions(&["oxide.staff.flight"]);
        assert!(staff.has("oxide.staff.flight"));
        for other in [
            "oxide.staff.flightx",
            "oxide.staff",
            "oxide.staff.fligh",
            "Oxide.Staff.Flight",
            "oxide.staff.vanish",
            "",
        ] {
            assert!(!staff.has(other), "{other}");
        }
        // A dot in a node is a dot, not PermissionsEx's "any character".
        assert!(!permissions(&["oxide.staff.flight"]).has("oxide-staff.flight"));
    }

    #[test]
    fn wildcards_and_negations_follow_permissionsex() {
        let all = permissions(&["oxide.*"]);
        assert!(all.has("oxide.staff.flight") && all.has("oxide"));
        assert!(!all.has("oxidefoo"));
        let staff = permissions(&["oxide.staff.*"]);
        assert!(staff.has("oxide.staff.flight") && staff.has("oxide.staff"));
        assert!(!staff.has("oxide.cosmetic.cape"));
        assert!(permissions(&["oxide.*.flight"]).has("oxide.staff.flight"));

        // The first node that matches decides, as in PermissionsEx.
        let denied = permissions(&["-oxide.staff.flight", "oxide.*"]);
        assert!(!denied.has("oxide.staff.flight"));
        assert!(denied.has("oxide.staff.vanish"));
        let granted = permissions(&["oxide.staff.flight", "-oxide.*"]);
        assert!(granted.has("oxide.staff.flight"));
        assert!(!granted.has("oxide.staff.vanish"));
        assert!(!permissions(&["-oxide.*"]).has("oxide.staff.flight"));
        assert_eq!(denied.nodes().len(), 2);
    }
}
