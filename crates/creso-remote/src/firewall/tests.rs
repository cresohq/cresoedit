use std::error::Error;
use std::fs;
use std::path::Path;

use tempfile::tempdir;

use super::detect::{
    detect_linux_firewall_hint_in, parse_ufw_default_input_accepts, parse_ufw_enabled,
    ufw_rules_allow_tcp_port,
};
use super::firewalld_zone::zone_xml_allows_tcp_port as firewalld_zone_xml_allows_tcp_port;
use super::{FirewallPortStatus, LinuxFirewallHint, LinuxFirewallKind};

#[test]
fn ufw_conf_parses_enabled_flag_with_comments_and_quotes() {
    assert!(parse_ufw_enabled("# comment\nENABLED=yes\nLOGLEVEL=low\n"));
    assert!(parse_ufw_enabled("ENABLED=\"YES\" # inline\n"));
    assert!(!parse_ufw_enabled("ENABLED=no\n"));
    assert!(!parse_ufw_enabled("# ENABLED=yes\n"));
}

#[test]
fn ufw_default_policy_detects_accept_vs_drop() {
    assert!(!parse_ufw_default_input_accepts(
        "DEFAULT_INPUT_POLICY=\"DROP\"\nDEFAULT_OUTPUT_POLICY=\"ACCEPT\"\n"
    ));
    assert!(!parse_ufw_default_input_accepts(
        "DEFAULT_INPUT_POLICY=\"REJECT\"\n"
    ));
    assert!(parse_ufw_default_input_accepts(
        "DEFAULT_INPUT_POLICY=\"ACCEPT\"\n"
    ));
}

#[test]
fn ufw_rules_match_tcp_single_port_subnet_range_and_ignore_udp() {
    let udp_only = "\
*filter
-A ufw-user-input -p udp --dport 4789 -j ACCEPT
-A ufw-user-input -p tcp --dport 53317 -j ACCEPT
COMMIT
";
    assert!(!ufw_rules_allow_tcp_port(udp_only, 4789));

    let exact_tcp = "-A ufw-user-input -p tcp --dport 4789 -j ACCEPT\n";
    assert!(ufw_rules_allow_tcp_port(exact_tcp, 4789));

    let lan_subnet = "-A ufw-user-input -p tcp --dport 4789 -s 192.168.10.0/24 -j ACCEPT\n";
    assert!(ufw_rules_allow_tcp_port(lan_subnet, 4789));

    let multiport_range = "-A ufw-user-input -p tcp -m multiport --dports 80,4780:4795 -j ACCEPT\n";
    assert!(ufw_rules_allow_tcp_port(multiport_range, 4789));
    assert!(!ufw_rules_allow_tcp_port(multiport_range, 4796));

    let loopback_only = "-A ufw-user-input -i lo -p tcp --dport 4789 -j ACCEPT\n";
    assert!(!ufw_rules_allow_tcp_port(loopback_only, 4789));

    let loopback_src = "-A ufw-user-input -s 127.0.0.1 -p tcp --dport 4789 -j ACCEPT\n";
    assert!(!ufw_rules_allow_tcp_port(loopback_src, 4789));

    let deny_before_allow = "\
-A ufw-user-input -p tcp --dport 4789 -j DROP
-A ufw-user-input -p tcp --dport 4789 -j ACCEPT
";
    assert!(!ufw_rules_allow_tcp_port(deny_before_allow, 4789));
}

#[test]
fn firewalld_zone_xml_matches_tcp_port_and_range() {
    let xml = r#"
<?xml version="1.0" encoding="utf-8"?>
<zone>
  <short>Public</short>
  <port protocol="udp" port="4789"/>
  <port port="4780-4790" protocol="tcp"/>
</zone>
"#;
    assert!(firewalld_zone_xml_allows_tcp_port(xml, 4789));
    assert!(!firewalld_zone_xml_allows_tcp_port(xml, 4791));

    let udp_only = r#"<zone><port protocol="udp" port="4789"/></zone>"#;
    assert!(!firewalld_zone_xml_allows_tcp_port(udp_only, 4789));
}

#[test]
fn firewalld_zone_xml_ignores_commented_out_ports() {
    let commented = r#"<zone><!-- <port port="4789" protocol="tcp"/> --></zone>"#;
    assert!(!firewalld_zone_xml_allows_tcp_port(commented, 4789));

    let multiline = r#"<?xml version="1.0" encoding="utf-8"?>
<zone>
  <!--
  <port port="4789" protocol="tcp"/>
  -->
  <port port="22" protocol="tcp"/>
</zone>"#;
    assert!(!firewalld_zone_xml_allows_tcp_port(multiline, 4789));
    assert!(firewalld_zone_xml_allows_tcp_port(multiline, 22));

    let active_after_comment = r#"<zone><!-- old --><port port="4789" protocol="tcp"/></zone>"#;
    assert!(firewalld_zone_xml_allows_tcp_port(
        active_after_comment,
        4789
    ));

    let unterminated = r#"<zone><!-- <port port="4789" protocol="tcp"/></zone>"#;
    assert!(!firewalld_zone_xml_allows_tcp_port(unterminated, 4789));

    let cdata =
        r#"<zone><description><![CDATA[<port port="4789" protocol="tcp"/>]]></description></zone>"#;
    assert!(!firewalld_zone_xml_allows_tcp_port(cdata, 4789));
}

#[test]
fn firewalld_zone_xml_only_counts_direct_zone_ports() {
    let rich_rule = r#"<zone>
  <rule family="ipv4">
    <source address="192.168.1.5"/>
    <port port="4789" protocol="tcp"/>
    <accept/>
  </rule>
</zone>"#;
    assert!(!firewalld_zone_xml_allows_tcp_port(rich_rule, 4789));

    let after_rule = r#"<zone><rule><port port="1" protocol="tcp"/><accept/></rule><port protocol='tcp' port='4789'></port></zone>"#;
    assert!(firewalld_zone_xml_allows_tcp_port(after_rule, 4789));
    assert!(!firewalld_zone_xml_allows_tcp_port(after_rule, 1));

    let outside_zone = r#"<port port="4789" protocol="tcp"/><zone></zone>"#;
    assert!(!firewalld_zone_xml_allows_tcp_port(outside_zone, 4789));

    let quoted_gt =
        r#"<zone><short a="x>y">Public</short><port port="4789" protocol="tcp"/></zone>"#;
    assert!(firewalld_zone_xml_allows_tcp_port(quoted_gt, 4789));
}

#[test]
fn detect_in_reports_blocked_ufw_and_clears_when_allowed() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let ufw_conf = dir.path().join("ufw.conf");
    let ufw_default = dir.path().join("default-ufw");
    let ufw_rules = dir.path().join("user.rules");
    let firewalld_dir = dir.path().join("firewalld");

    fs::write(&ufw_conf, "ENABLED=yes\n")?;
    fs::write(&ufw_default, "DEFAULT_INPUT_POLICY=\"DROP\"\n")?;
    fs::write(
        &ufw_rules,
        "-A ufw-user-input -p tcp --dport 53317 -j ACCEPT\n",
    )?;

    let blocked = detect_linux_firewall_hint_in(
        4789,
        &ufw_conf,
        &ufw_default,
        &ufw_rules,
        &firewalld_dir,
        || false,
    );
    assert_eq!(
        blocked,
        Some(LinuxFirewallHint {
            firewall: LinuxFirewallKind::Ufw,
            status: FirewallPortStatus::Blocked,
            port: 4789,
            command: String::from("sudo ufw allow 4789/tcp"),
        })
    );

    fs::write(
        &ufw_rules,
        "-A ufw-user-input -p tcp --dport 4789 -j ACCEPT\n",
    )?;
    let allowed = detect_linux_firewall_hint_in(
        4789,
        &ufw_conf,
        &ufw_default,
        &ufw_rules,
        &firewalld_dir,
        || true,
    );
    assert_eq!(allowed, None);

    Ok(())
}

#[test]
fn detect_in_reports_unverified_when_ufw_rules_unreadable() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let ufw_conf = dir.path().join("ufw.conf");
    let ufw_default = dir.path().join("default-ufw");
    let missing_rules = dir.path().join("missing-user.rules");

    fs::write(&ufw_conf, "ENABLED=yes\n")?;
    fs::write(&ufw_default, "DEFAULT_INPUT_POLICY=\"DROP\"\n")?;

    let hint = detect_linux_firewall_hint_in(
        4789,
        &ufw_conf,
        &ufw_default,
        &missing_rules,
        Path::new("/nonexistent-firewalld"),
        || false,
    );
    assert_eq!(
        hint,
        Some(LinuxFirewallHint::ufw(
            4789,
            FirewallPortStatus::ActiveUnverified
        ))
    );
    Ok(())
}

#[test]
fn detect_in_checks_firewalld_when_ufw_is_disabled() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let ufw_conf = dir.path().join("ufw.conf");
    let ufw_default = dir.path().join("default-ufw");
    let ufw_rules = dir.path().join("user.rules");
    let firewalld_dir = dir.path().join("firewalld");
    let zones_dir = firewalld_dir.join("zones");
    fs::create_dir_all(&zones_dir)?;

    fs::write(&ufw_conf, "ENABLED=no\n")?;
    fs::write(firewalld_dir.join("firewalld.conf"), "DefaultZone=home\n")?;
    fs::write(
        zones_dir.join("home.xml"),
        "<zone><service name=\"ssh\"/></zone>\n",
    )?;

    let hint = detect_linux_firewall_hint_in(
        4800,
        &ufw_conf,
        &ufw_default,
        &ufw_rules,
        &firewalld_dir,
        || true,
    );
    assert_eq!(
        hint,
        Some(LinuxFirewallHint::firewalld(
            4800,
            FirewallPortStatus::ActiveUnverified
        ))
    );

    fs::write(
        zones_dir.join("home.xml"),
        "<zone><!-- <port protocol=\"tcp\" port=\"4800\"/> --></zone>\n",
    )?;
    let commented = detect_linux_firewall_hint_in(
        4800,
        &ufw_conf,
        &ufw_default,
        &ufw_rules,
        &firewalld_dir,
        || true,
    );
    assert_eq!(
        commented,
        Some(LinuxFirewallHint::firewalld(
            4800,
            FirewallPortStatus::ActiveUnverified
        ))
    );

    fs::write(
        zones_dir.join("home.xml"),
        "<zone><port protocol=\"tcp\" port=\"4800\"/></zone>\n",
    )?;
    let allowed = detect_linux_firewall_hint_in(
        4800,
        &ufw_conf,
        &ufw_default,
        &ufw_rules,
        &firewalld_dir,
        || true,
    );
    assert_eq!(allowed, None);

    Ok(())
}
