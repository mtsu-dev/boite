//! What the kernel refuses to a program in a closed room, as the small program that decides it.
//!
//! No namespace of its own, no mount, no look into another process, no key of the user, no door to the services of the
//! machine. Who runs under it hands it on to all it starts, and nobody takes it off.

use anyhow::{Result, bail};

const LOAD: u16 = 0x20;
const IS: u16 = 0x15;
const HAS: u16 = 0x45;
const END: u16 = 0x06;

const ALLOW: u32 = 0x7fff_0000;
const KILL: u32 = 0x8000_0000;
const NOT_PERMITTED: u32 = 0x0005_0000 | 1;
/// A C library that hears this uses the older call, whose flags can be read.
const UNKNOWN: u32 = 0x0005_0000 | 38;

/// Where the kernel puts what it asks about.
const NUMBER: u32 = 0;
const SYSTEM: u32 = 4;
const FIRST: u32 = 16;

/// Every kind of namespace.
const NAMESPACES: u32 = 0x7e02_0000;
const UNIX: u32 = 1;
const CLONE3: u32 = 435;
/// The same numbers on every processor: `io_uring`, the ways to mount, a look into another process.
const EVERYWHERE: [u32; 11] = [425, 426, 427, 428, 429, 430, 431, 432, 433, 438, 442];

/// The numbers of one kind of processor.
struct Numbers {
    system: u32,
    clone: u32,
    socket: u32,
    /// Mounts, namespaces, other processes, keys, clocks, modules, tracing.
    refused: &'static [u32],
    /// Whether a bit of the number opens a second table of calls.
    has_two_tables: bool,
}

const NUMBERS: Option<Numbers> = if cfg!(target_arch = "x86_64") {
    Some(Numbers {
        system: 0xc000_003e,
        clone: 56,
        socket: 41,
        refused: &[
            101, 155, 161, 165, 166, 169, 175, 176, 246, 248, 249, 250, 272, 298, 303, 304, 308, 310, 311, 313, 321,
            323,
        ],
        has_two_tables: true,
    })
} else if cfg!(target_arch = "aarch64") {
    Some(Numbers {
        system: 0xc000_00b7,
        clone: 220,
        socket: 198,
        refused: &[
            39, 40, 41, 51, 97, 104, 105, 106, 117, 142, 217, 218, 219, 241, 264, 265, 268, 270, 271, 273, 280, 282,
        ],
        has_two_tables: false,
    })
} else {
    None
};

/// The filter, as the kernel takes it.
pub fn filter() -> Result<Vec<u8>> {
    let Some(numbers) = NUMBERS else {
        bail!("execution.linux.arch: seccomp protection supports x64 and arm64 only");
    };
    let mut steps = vec![(LOAD, 0, 0, SYSTEM), (IS, 1, 0, numbers.system), (END, 0, 0, KILL), (LOAD, 0, 0, NUMBER)];
    let mut refuse = |test: u16, value: u32, answer: u32| steps.extend([(test, 0, 1, value), (END, 0, 0, answer)]);
    if numbers.has_two_tables {
        refuse(HAS, 0x4000_0000, KILL);
    }
    refuse(IS, CLONE3, UNKNOWN);
    numbers.refused.iter().chain(&EVERYWHERE).for_each(|call| refuse(IS, *call, NOT_PERMITTED));
    // A socket with a name in a folder crosses the walls of the network. A pair without one stays.
    steps.extend([(IS, 0, 4, numbers.socket), (LOAD, 0, 0, FIRST), (IS, 0, 1, UNIX), (END, 0, 0, NOT_PERMITTED)]);
    steps.push((LOAD, 0, 0, NUMBER));
    steps.extend([(IS, 0, 3, numbers.clone), (LOAD, 0, 0, FIRST), (HAS, 0, 1, NAMESPACES), (END, 0, 0, NOT_PERMITTED)]);
    steps.push((END, 0, 0, ALLOW));
    let bytes = steps.into_iter().flat_map(|(code, yes, no, value): (u16, u8, u8, u32)| {
        let ([a, b], [c, d, e, f]) = (code.to_ne_bytes(), value.to_ne_bytes());
        [a, b, yes, no, c, d, e, f]
    });
    Ok(bytes.collect())
}
