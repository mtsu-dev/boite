//! Which adapters are on a real network, as the kernel has them.

use std::{collections::HashSet, fs, path::Path};

/// Whether an adapter is one of the network that this machine is on: a card, or a bridge that a card is in. A machine
/// without any card is a guest whose adapter is made by its host, so there the names tell. `is_made` knows them.
pub fn adapters(is_made: fn(&str) -> bool) -> Box<dyn Fn(&str) -> bool> {
    of(Path::new("/sys/class/net"), is_made)
}

fn of(root: &Path, is_made: fn(&str) -> bool) -> Box<dyn Fn(&str) -> bool> {
    let list = |folder: &Path| -> Vec<String> {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
    };
    let has = |name: &str, what: &str| root.join(name).join(what).exists();
    let (cards, others): (Vec<_>, Vec<_>) = list(root).into_iter().partition(|name| has(name, "device"));
    if cards.is_empty() {
        let kept = others.into_iter().filter(|name| has(name, "bridge") || has(name, "tun_flags"));
        let kept: HashSet<_> = kept.collect();
        return Box::new(move |name| !is_made(name) && !kept.contains(name));
    }
    let holds_a_card = |name: &String| list(&root.join(name).join("brif")).iter().any(|port| cards.contains(port));
    let bridges: Vec<_> = others.into_iter().filter(holds_a_card).collect();
    let real: HashSet<_> = cards.into_iter().chain(bridges).collect();
    Box::new(move |name| real.contains(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;

    #[test]
    fn a_card_and_the_bridge_it_is_in_are_on_a_real_network() {
        let root = std::env::temp_dir().join(format!("boite-adapters-{}", process::id()));
        let judged = |case: &str, made: &[&str], names: [&str; 4]| {
            let root = root.join(case);
            made.iter().for_each(|path| fs::create_dir_all(root.join(path)).unwrap());
            let is_real = of(&root, |name| name.starts_with("docker"));
            names.map(is_real)
        };
        let machine = ["enp3s0/device", "vmbr0/brif/enp3s0", "vmbr0/bridge", "br0/brif/veth1", "br0/bridge", "wg0"];
        assert_eq!(judged("machine", &machine, ["enp3s0", "vmbr0", "br0", "wg0"]), [true, true, false, false]);
        let guest = ["eth0", "docker0", "br0/bridge", "vpn/tun_flags"];
        assert_eq!(judged("guest", &guest, ["eth0", "docker0", "br0", "vpn"]), [true, false, false, false]);
        fs::remove_dir_all(root).unwrap();
    }
}
