//! Best-effort Linux host firewall detection for Remote Companion LAN access.
//!
//! Many Linux distributions enable `ufw` or `firewalld` with a default-drop incoming policy.
//! When the Remote Companion listens on the LAN (`0.0.0.0`), those firewalls silently drop
//! incoming phone connections so the browser opens a blank page and times out. Inspecting
//! world-readable firewall config/rules lets Settings → Remote surface an actionable command.

#[cfg(target_os = "linux")]
use std::path::Path;

/// Linux host firewall detected as active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxFirewallKind {
    /// Uncomplicated Firewall (`ufw`).
    Ufw,
    /// `firewalld`.
    Firewalld,
}

impl LinuxFirewallKind {
    /// Short human-readable firewall name for UI labels.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Ufw => "UFW",
            Self::Firewalld => "firewalld",
        }
    }
}

/// Confidence level for whether the detected firewall blocks the Remote Companion TCP port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirewallPortStatus {
    /// Confirmed: the firewall drops incoming traffic by default and has no allow rule for the port.
    Blocked,
    /// The firewall is enabled, but its active rules could not be fully verified without root.
    ActiveUnverified,
}

/// Actionable hint shown when a Linux host firewall may block LAN connections to the server port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxFirewallHint {
    /// Which firewall was detected.
    pub firewall: LinuxFirewallKind,
    /// Whether blocking was confirmed or only inferred from an active firewall.
    pub status: FirewallPortStatus,
    /// TCP port the Remote Companion listens on.
    pub port: u16,
    /// Shell command that opens the TCP port in this firewall.
    pub command: String,
}

impl LinuxFirewallHint {
    /// Builds a UFW hint for `port`.
    #[must_use]
    pub fn ufw(port: u16, status: FirewallPortStatus) -> Self {
        Self {
            firewall: LinuxFirewallKind::Ufw,
            status,
            port,
            command: format!("sudo ufw allow {port}/tcp"),
        }
    }

    /// Builds a `firewalld` hint for `port`.
    #[must_use]
    pub fn firewalld(port: u16, status: FirewallPortStatus) -> Self {
        Self {
            firewall: LinuxFirewallKind::Firewalld,
            status,
            port,
            command: format!(
                "sudo firewall-cmd --add-port={port}/tcp --permanent && sudo firewall-cmd --reload"
            ),
        }
    }
}

/// Checks whether a Linux host firewall is likely blocking incoming LAN TCP traffic on `port`.
///
/// Performs filesystem reads and (for `firewalld`) a quick `systemctl is-active` check, so callers
/// in UI crates must invoke this on a background thread. Always returns `None` on non-Linux hosts.
#[must_use]
#[cfg_attr(
    not(target_os = "linux"),
    expect(
        clippy::missing_const_for_fn,
        reason = "only the non-Linux stub is const-eligible; the Linux body does I/O"
    )
)]
pub fn detect_linux_firewall_hint(port: u16) -> Option<LinuxFirewallHint> {
    #[cfg(target_os = "linux")]
    {
        detect::detect_linux_firewall_hint_in(
            port,
            Path::new("/etc/ufw/ufw.conf"),
            Path::new("/etc/default/ufw"),
            Path::new("/etc/ufw/user.rules"),
            Path::new("/etc/firewalld"),
            is_firewalld_service_active,
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = port;
        None
    }
}

#[cfg(target_os = "linux")]
fn is_firewalld_service_active() -> bool {
    if Path::new("/run/firewalld/firewalld.pid").exists() {
        return true;
    }
    std::process::Command::new("systemctl")
        .args(["is-active", "--quiet", "firewalld"])
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(any(target_os = "linux", test))]
mod detect {
    use std::fs;
    use std::path::Path;

    use super::{FirewallPortStatus, LinuxFirewallHint};

    pub(super) fn detect_linux_firewall_hint_in(
        port: u16,
        ufw_conf_path: &Path,
        ufw_default_path: &Path,
        ufw_user_rules_path: &Path,
        firewalld_dir: &Path,
        firewalld_active: impl FnOnce() -> bool,
    ) -> Option<LinuxFirewallHint> {
        if let Some(hint) = check_ufw_in(port, ufw_conf_path, ufw_default_path, ufw_user_rules_path)
        {
            return Some(hint);
        }

        // If UFW is explicitly enabled and already allows the port (or defaults to ACCEPT),
        // do not fall through to firewalld.
        if fs::read_to_string(ufw_conf_path).is_ok_and(|text| parse_ufw_enabled(&text)) {
            return None;
        }

        if firewalld_active() {
            return check_firewalld_in(port, firewalld_dir);
        }

        None
    }

    fn check_ufw_in(
        port: u16,
        ufw_conf_path: &Path,
        ufw_default_path: &Path,
        ufw_user_rules_path: &Path,
    ) -> Option<LinuxFirewallHint> {
        let conf = fs::read_to_string(ufw_conf_path).ok()?;
        if !parse_ufw_enabled(&conf) {
            return None;
        }

        if let Ok(default_cfg) = fs::read_to_string(ufw_default_path)
            && parse_ufw_default_input_accepts(&default_cfg)
        {
            return None;
        }

        fs::read_to_string(ufw_user_rules_path).map_or_else(
            |_| {
                Some(LinuxFirewallHint::ufw(
                    port,
                    FirewallPortStatus::ActiveUnverified,
                ))
            },
            |rules| {
                (!ufw_rules_allow_tcp_port(&rules, port))
                    .then(|| LinuxFirewallHint::ufw(port, FirewallPortStatus::Blocked))
            },
        )
    }

    fn check_firewalld_in(port: u16, firewalld_dir: &Path) -> Option<LinuxFirewallHint> {
        let default_zone = fs::read_to_string(firewalld_dir.join("firewalld.conf"))
            .ok()
            .and_then(|conf| parse_firewalld_default_zone(&conf))
            .unwrap_or_else(|| String::from("public"));

        if default_zone.eq_ignore_ascii_case("trusted") {
            return None;
        }

        let zone_xml_path = firewalld_dir
            .join("zones")
            .join(format!("{default_zone}.xml"));
        if let Ok(xml) = fs::read_to_string(&zone_xml_path)
            && firewalld_zone_xml_allows_tcp_port(&xml, port)
        {
            return None;
        }

        Some(LinuxFirewallHint::firewalld(
            port,
            FirewallPortStatus::ActiveUnverified,
        ))
    }

    /// Parses `ENABLED=yes` from `/etc/ufw/ufw.conf`.
    pub(super) fn parse_ufw_enabled(conf: &str) -> bool {
        parse_key_value(conf, "ENABLED").is_some_and(|val| val.eq_ignore_ascii_case("yes"))
    }

    /// Returns `true` when `/etc/default/ufw` sets `DEFAULT_INPUT_POLICY="ACCEPT"`.
    pub(super) fn parse_ufw_default_input_accepts(default_cfg: &str) -> bool {
        parse_key_value(default_cfg, "DEFAULT_INPUT_POLICY")
            .is_some_and(|val| val.eq_ignore_ascii_case("ACCEPT"))
    }

    /// Parses `DefaultZone=...` from `/etc/firewalld/firewalld.conf`.
    fn parse_firewalld_default_zone(conf: &str) -> Option<String> {
        parse_key_value(conf, "DefaultZone")
            .filter(|val| !val.is_empty())
            .map(str::to_owned)
    }

    fn parse_key_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
        for raw_line in text.lines() {
            let without_comment = raw_line.split('#').next().unwrap_or_default().trim();
            if without_comment.is_empty() {
                continue;
            }
            let Some((lhs, rhs)) = without_comment.split_once('=') else {
                continue;
            };
            if lhs.trim().eq_ignore_ascii_case(key) {
                return Some(rhs.trim().trim_matches('"').trim_matches('\''));
            }
        }
        None
    }

    /// Returns `true` when `/etc/ufw/user.rules` contains a non-loopback `ufw-user-input` allow
    /// rule that permits incoming TCP traffic to `port` before any unconditional drop/reject for
    /// that port.
    pub(super) fn ufw_rules_allow_tcp_port(rules: &str, port: u16) -> bool {
        for raw_line in rules.lines() {
            let line = raw_line.trim();
            if line.is_empty()
                || line.starts_with('#')
                || line.starts_with(':')
                || line.starts_with('*')
            {
                continue;
            }
            match evaluate_ufw_input_rule(line, port) {
                UfwRuleMatch::Allows => return true,
                UfwRuleMatch::UnconditionalDeny => return false,
                UfwRuleMatch::NoMatch => {}
            }
        }
        false
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum UfwRuleMatch {
        Allows,
        UnconditionalDeny,
        NoMatch,
    }

    fn evaluate_ufw_input_rule(line: &str, port: u16) -> UfwRuleMatch {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let Some(&action) = tokens.first() else {
            return UfwRuleMatch::NoMatch;
        };
        let Some(&chain) = tokens.get(1) else {
            return UfwRuleMatch::NoMatch;
        };
        if (action != "-A" && action != "-I") || chain != "ufw-user-input" {
            return UfwRuleMatch::NoMatch;
        }

        let mut proto: Option<&str> = None;
        let mut proto_negated = false;
        let mut target: Option<&str> = None;
        let mut has_dport_clause = false;
        let mut dport_matches = false;
        let mut dport_negated = false;
        let mut loopback_only = false;
        let mut has_source_filter = false;

        let mut i = 2_usize;
        while let Some(&tok) = tokens.get(i) {
            let negated = tok == "!";
            let flag_idx = if negated { i.saturating_add(1) } else { i };
            let Some(&flag) = tokens.get(flag_idx) else {
                break;
            };
            let value = tokens.get(flag_idx.saturating_add(1)).copied();

            match flag {
                "-p" | "--protocol" => {
                    if let Some(val) = value {
                        proto = Some(val);
                        proto_negated = negated;
                        i = flag_idx.saturating_add(2);
                        continue;
                    }
                }
                "--dport" | "--destination-port" | "--dports" | "--destination-ports" => {
                    if let Some(val) = value {
                        has_dport_clause = true;
                        if negated {
                            dport_negated = true;
                        } else if port_spec_matches(val, port, ':') {
                            dport_matches = true;
                        }
                        i = flag_idx.saturating_add(2);
                        continue;
                    }
                }
                "-j" | "--jump" => {
                    if let Some(val) = value {
                        target = Some(val);
                        i = flag_idx.saturating_add(2);
                        continue;
                    }
                }
                "-i" | "--in-interface" => {
                    if let Some(val) = value {
                        if !negated && val == "lo" {
                            loopback_only = true;
                        }
                        i = flag_idx.saturating_add(2);
                        continue;
                    }
                }
                "-s" | "--source" => {
                    if let Some(val) = value {
                        has_source_filter = true;
                        if !negated && is_loopback_source(val) {
                            loopback_only = true;
                        }
                        i = flag_idx.saturating_add(2);
                        continue;
                    }
                }
                _ => {}
            }

            i = flag_idx.saturating_add(1);
        }

        if loopback_only || proto_negated || dport_negated {
            return UfwRuleMatch::NoMatch;
        }

        let tcp_matches =
            proto.is_none_or(|p| p.eq_ignore_ascii_case("tcp") || p.eq_ignore_ascii_case("all"));
        if !tcp_matches {
            return UfwRuleMatch::NoMatch;
        }

        let port_covered = !has_dport_clause || dport_matches;
        if !port_covered {
            return UfwRuleMatch::NoMatch;
        }

        match target {
            Some("ACCEPT" | "ufw-user-limit-accept") => UfwRuleMatch::Allows,
            Some("DROP" | "REJECT") if !has_source_filter => UfwRuleMatch::UnconditionalDeny,
            _ => UfwRuleMatch::NoMatch,
        }
    }

    fn is_loopback_source(spec: &str) -> bool {
        let addr = spec.split('/').next().unwrap_or(spec);
        addr == "127.0.0.1" || addr == "127.0.0.0" || addr == "::1"
    }

    fn port_spec_matches(spec: &str, port: u16, range_sep: char) -> bool {
        for item in spec.split(',') {
            let trimmed = item.trim();
            if let Some((start_s, end_s)) = trimmed.split_once(range_sep) {
                if let (Ok(start), Ok(end)) =
                    (start_s.trim().parse::<u16>(), end_s.trim().parse::<u16>())
                    && start <= port
                    && port <= end
                {
                    return true;
                }
            } else if let Ok(single) = trimmed.parse::<u16>()
                && single == port
            {
                return true;
            }
        }
        false
    }

    /// Checks whether a `firewalld` zone XML file explicitly allows TCP traffic on `port`.
    pub(super) fn firewalld_zone_xml_allows_tcp_port(xml: &str, port: u16) -> bool {
        let mut rest = xml;
        while let Some(start) = rest.find("<port") {
            let after_tag = rest.get(start.saturating_add(5)..).unwrap_or_default();
            // Ensure `<port` is followed by whitespace (not `<ports>` etc.).
            if !after_tag.starts_with(char::is_whitespace) {
                rest = after_tag;
                continue;
            }
            let Some(end) = after_tag.find('>') else {
                break;
            };
            let attrs = after_tag.get(..end).unwrap_or_default();
            let proto = extract_xml_attr(attrs, "protocol");
            let port_attr = extract_xml_attr(attrs, "port");
            if proto.is_some_and(|p| p.eq_ignore_ascii_case("tcp"))
                && port_attr.is_some_and(|spec| port_spec_matches(spec, port, '-'))
            {
                return true;
            }
            rest = after_tag.get(end.saturating_add(1)..).unwrap_or_default();
        }
        false
    }

    fn extract_xml_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
        for quote in ['"', '\''] {
            let needle = format!("{name}={quote}");
            if let Some(pos) = attrs.find(&needle) {
                let value_start = pos.saturating_add(needle.len());
                let tail = attrs.get(value_start..)?;
                if let Some(end) = tail.find(quote) {
                    return tail.get(..end);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
