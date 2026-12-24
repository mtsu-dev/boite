//! What somebody this machine is shared with reaches of it, read in the rules of the tailnet: Boite alone, or more.
//!
//! A machine that a rule names in a way that is not resolved here counts as this one, so the answer errs towards more.

use super::shares::Device;
use api::contacts::Reachable;
use serde_json::Value;
use std::net::Ipv4Addr;

/// The answer, and what to add to the rules when it is more.
pub fn judge(rules: &Value, own: &Device, port: u16) -> (Reachable, Option<String>) {
    if !rules.is_object() {
        return (Reachable::Unknown, None);
    }
    let address = own.addresses.iter().find(|address| address.starts_with("100.")).or(own.addresses.first());
    let address = address.map_or("", String::as_str);
    let (acls, grants) = (rules["acls"].as_array(), rules["grants"].as_array());
    // Without any, everybody reaches everything.
    let has_none = acls.is_none() && grants.is_none();
    let target = Target { own, address, hosts: &rules["hosts"] };
    let is_open = has_none
        || acls.into_iter().flatten().any(|rule| {
            let to = rule["dst"].as_array().into_iter().flatten();
            rule["action"] == "accept"
                && is_for_shared(rule)
                && to.map(Value::as_str).any(|to| opens(&target, to, port))
        })
        || grants.into_iter().flatten().any(|rule| {
            let mut to = rule["dst"].as_array().into_iter().flatten();
            is_for_shared(rule) && to.any(|to| to.as_str().is_none_or(|to| target.is_in(to))) && grants_more(rule, port)
        });
    if is_open { (Reachable::Open, Some(fix(address, port, has_none))) } else { (Reachable::Restricted, None) }
}

/// This machine, as rules may call it.
struct Target<'a> {
    own: &'a Device,
    address: &'a str,
    hosts: &'a Value,
}

impl Target<'_> {
    fn is_in(&self, named: &str) -> bool {
        let Self { own, address, hosts } = self;
        let short = own.name.split('.').next().unwrap_or_default();
        if named == "*" || named == *address || named.strip_suffix("/32") == Some(address) {
            return true;
        }
        if named == own.name || named == short {
            return true;
        }
        if named.starts_with("tag:") {
            return own.tags.iter().any(|tag| tag == named);
        }
        if named.starts_with("autogroup:") {
            return named == "autogroup:tagged" && !own.tags.is_empty();
        }
        match hosts[named].as_str() {
            Some(alias) => alias == *address || alias.split_once('/').is_some_and(|range| holds(range, address)),
            None => true,
        }
    }
}

fn is_for_shared(rule: &Value) -> bool {
    rule["src"].as_array().is_some_and(|from| from.iter().any(|from| from == "*" || from == "autogroup:shared"))
}

/// Whether a destination, `host:ports`, lets more of this machine be reached than Boite.
fn opens(target: &Target, to: Option<&str>, port: u16) -> bool {
    to.is_none_or(|to| {
        let (host, ports) = to.rsplit_once(':').unwrap_or((to, "*"));
        target.is_in(host) && has_other(ports, port)
    })
}

/// Whether a list such as `22,1000-2000` holds any port but this one.
fn has_other(ports: &str, port: u16) -> bool {
    let port = port.to_string();
    let is_it = |part: &str| part == port || part.split_once('-') == Some((&port, &port));
    !ports.split(',').map(str::trim).all(is_it)
}

/// The same for what a grant opens, such as `tcp:443`.
fn grants_more(rule: &Value, port: u16) -> bool {
    let Some(ways) = rule["ip"].as_array() else { return true };
    ways.iter().any(|way| match way.as_str().map(|way| way.trim().split_once(':').ok_or(way.trim())) {
        Some(Ok(("tcp", ports)) | Err(ports)) => has_other(ports, port),
        Some(Ok(_)) | None => true,
    })
}

/// Whether a range holds an address. One that cannot be read may.
fn holds((base, bits): (&str, &str), address: &str) -> bool {
    let bits = bits.parse::<u32>().ok().filter(|bits| *bits <= 32);
    let (Ok(base), Ok(address), Some(bits)) = (base.parse::<Ipv4Addr>(), address.parse::<Ipv4Addr>(), bits) else {
        return true;
    };
    (base.to_bits() ^ address.to_bits()).checked_shr(32 - bits).unwrap_or_default() == 0
}

/// What an owner adds for those this machine is shared with to reach Boite, and nothing else.
fn fix(address: &str, port: u16, has_none: bool) -> String {
    let then = if has_none {
        "// The tailnet runs the default allow-all policy: write \"acls\" with your own rules first, or this rule alone \
         cuts every other access."
    } else {
        "// Then remove \"*\" and \"autogroup:shared\" from the \"src\" of every other rule that reaches this machine."
    };
    format!(
        "// Add to \"acls\": shared users reach Boite on this machine only.\n\
         {{\"action\":\"accept\",\"src\":[\"autogroup:shared\"],\"dst\":[\"{address}:{port}\"]}}\n{then}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn whoever_is_shared_with_reaches_boite_or_more() {
        let own = Device {
            id: "n1".into(),
            name: "studio.tail1234.ts.net".into(),
            addresses: vec!["100.101.102.103".into(), "fd7a:115c:a1e0::1".into()],
            tags: vec!["tag:boite".into()],
        };
        let shared = |to: &str| json!({ "action": "accept", "src": ["autogroup:shared"], "dst": [to] });
        let all = |to: &str| json!({ "action": "accept", "src": ["*"], "dst": [to] });
        let only = shared("100.101.102.103:4317");
        let grant =
            |to: &str, ip: &str| json!({ "grants": [{ "src": ["autogroup:shared"], "dst": [to], "ip": [ip] }] });
        let named = |name: &str, at: &str| json!({ "hosts": { name: at }, "acls": [all(&format!("{name}:*")), only] });
        let members = json!({ "action": "accept", "src": ["autogroup:member"], "dst": ["*:*"] });
        let restricted = [
            json!({ "acls": [only] }),
            json!({ "acls": [shared("tag:boite:4317-4317")] }),
            json!({ "acls": [members, only] }),
            json!({ "acls": [all("tag:other:*")] }),
            named("nas", "100.64.0.9"),
            named("lab", "100.100.0.0/16"),
            grant("tag:boite", "tcp:4317"),
        ];
        let open = [
            json!({}),
            json!({ "acls": [all("*:*")] }),
            json!({ "acls": [shared("studio:22,4317")] }),
            json!({ "acls": [all("group:eng:*")] }),
            named("tailnet", "100.64.0.0/10"),
            named("v6", "fd7a:115c:a1e0::/48"),
            grant("tag:boite", "*"),
            grant("*", "udp:4317"),
        ];
        for (all, is) in [(&restricted[..], Reachable::Restricted), (&open[..], Reachable::Open)] {
            all.iter().for_each(|rules| assert_eq!(judge(rules, &own, 4317).0, is, "{rules}"));
        }
        assert_eq!(judge(&Value::Null, &own, 4317), (Reachable::Unknown, None));
        let fix = judge(&json!({}), &own, 4317).1.unwrap();
        assert_eq!(serde_json::from_str::<Value>(fix.lines().nth(1).unwrap()).unwrap(), only);
    }
}
