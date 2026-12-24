//! Eight words that two people read to each other to know that nobody stands between their machines.

use sha2::{Digest, Sha256};

/// Every version has the same words in the same order: the two sides would read something else otherwise.
#[rustfmt::skip]
const WORDS: [&str; 256] = [
    "acorn", "amber", "anchor", "apple", "arrow", "aspen", "atlas", "autumn", "badge", "bamboo", "banjo", "barley", "basil", "beacon", "berry", "birch",
    "bison", "blossom", "bonfire", "breeze", "brook", "bubble", "cabin", "cactus", "camel", "candle", "canyon", "canvas", "carbon", "cargo", "castle", "cedar",
    "cherry", "chess", "cider", "cinder", "citrus", "clover", "cobalt", "comet", "compass", "copper", "coral", "cotton", "cougar", "crane", "crater", "cricket",
    "crystal", "cypress", "daisy", "dawn", "delta", "desert", "diamond", "dolphin", "domino", "dragon", "drum", "dune", "eagle", "echo", "ember", "emerald",
    "falcon", "feather", "fern", "fiddle", "fig", "firefly", "fjord", "flame", "flint", "forest", "fossil", "fox", "galaxy", "garden", "garnet", "geyser",
    "ginger", "glacier", "globe", "granite", "grape", "gravel", "harbor", "harvest", "hazel", "heron", "hickory", "honey", "horizon", "hornet", "iceberg", "igloo",
    "indigo", "iris", "island", "ivory", "jade", "jaguar", "jasmine", "jelly", "jungle", "juniper", "kayak", "kernel", "kettle", "kiwi", "koala", "lagoon",
    "lantern", "lark", "lava", "lemon", "lilac", "lily", "linen", "lion", "lizard", "lotus", "lunar", "magnet", "mango", "maple", "marble", "meadow",
    "melon", "meteor", "mint", "mirror", "mist", "monsoon", "moose", "mosaic", "moss", "mountain", "mulberry", "nectar", "needle", "nest", "nickel", "nutmeg",
    "oak", "oasis", "ocean", "olive", "onyx", "opal", "orbit", "orchid", "otter", "owl", "oyster", "paddle", "palm", "panda", "papaya", "parrot",
    "pebble", "pelican", "pepper", "pine", "planet", "plum", "polar", "pollen", "pony", "poppy", "prairie", "prism", "pumpkin", "quartz", "quill", "rabbit",
    "raven", "reef", "ribbon", "river", "robin", "rocket", "ruby", "saddle", "saffron", "salmon", "sandal", "sapphire", "satin", "sequoia", "shadow", "shell",
    "silver", "sparrow", "spruce", "squid", "star", "stone", "storm", "summit", "sunset", "swan", "tango", "thistle", "thunder", "tiger", "timber", "topaz",
    "tulip", "tundra", "turtle", "valley", "velvet", "violet", "volcano", "walnut", "walrus", "willow", "winter", "wolf", "yarrow", "zebra", "zephyr", "zinc",
    "badger", "beetle", "bramble", "buffalo", "butter", "cliff", "cloud", "coconut", "cocoa", "condor", "dahlia", "ferret", "frost", "gecko", "gull", "hawk",
    "hedge", "jasper", "lichen", "llama", "lynx", "maize", "marsh", "nova", "orca", "peach", "quail", "sable", "sage", "tide", "wren", "yak",
];

/// The words of two public keys, whichever is named first.
pub fn fingerprint(mut keys: [&str; 2]) -> String {
    keys.sort_unstable();
    let digest = Sha256::digest(keys.join("\n"));
    digest[..8].iter().map(|byte| WORDS[usize::from(*byte)]).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_read_the_same_words() {
        let words = fingerprint(["a key", "another"]);
        assert_eq!(words, "satin lunar otter clover iceberg moss cabin gravel");
        assert_eq!(words, fingerprint(["another", "a key"]));
        assert_ne!(words, fingerprint(["a key", "a third"]));
    }
}
