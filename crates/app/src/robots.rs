//! The robot that a mochi wears: a family and seven small numbers, as `packages/contracts/src/robots.ts` writes them in
//! its profile. One that chose nothing wears the robot that its id draws, the same one everywhere.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Jelly,
    Bubble,
    Capsule,
    Retro,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Robot {
    pub family: Family,
    pub shape: u8,
    pub color: u8,
    pub eyes: u8,
    pub mouth: u8,
    pub top: u8,
    pub cheeks: u8,
    pub gear: u8,
}

/// The colours from this one on are the soft ones, the only ones that some families had.
const SOFT: u8 = 9;

/// The eyes of one that failed.
const DIZZY: u8 = 14;

/// What a person chooses of a robot beside its family, in the order it is dressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Shape,
    Color,
    Eyes,
    Mouth,
    Top,
    Cheeks,
    Gear,
}

impl Part {
    pub const ALL: [Self; 7] = [Self::Shape, Self::Color, Self::Eyes, Self::Mouth, Self::Top, Self::Cheeks, Self::Gear];

    /// How many there are, the same for every family.
    pub const fn many(self) -> u8 {
        match self {
            Self::Shape => 6,
            Self::Color | Self::Top => 18,
            Self::Eyes => 16,
            Self::Mouth => 12,
            Self::Cheeks => 4,
            Self::Gear => 5,
        }
    }

    /// Its first is to wear none.
    pub const fn is_optional(self) -> bool {
        matches!(self, Self::Mouth | Self::Top | Self::Cheeks | Self::Gear)
    }
}

/// What the numbers of an older code meant: that of its shape, its colour, its face and its top.
struct Old {
    shapes: u8,
    soft: bool,
    /// The eyes and the mouth of each face.
    faces: &'static [(u8, u8)],
    /// Each top, with the gear it came with.
    tops: &'static [(u8, u8)],
    cheeks: u8,
}

const JELLY: Old = Old {
    shapes: 6,
    soft: false,
    faces: &[(0, 1), (1, 2), (4, 4), (5, 3), (6, 2), (7, 6), (7, 10), (8, 7)],
    tops: &[(0, 0), (3, 0), (5, 0), (2, 0), (4, 0), (6, 0), (7, 0), (9, 0)],
    cheeks: 1,
};
const BUBBLE: Old = Old {
    shapes: 4,
    soft: true,
    faces: &[(2, 0), (3, 0), (4, 0), (5, 0), (6, 0)],
    tops: &[(0, 0), (1, 0), (6, 0), (13, 0), (11, 0), (0, 1), (9, 0)],
    cheeks: 1,
};
const CAPSULE: Old = Old {
    shapes: 4,
    soft: true,
    faces: &[(3, 0), (2, 0), (8, 0), (5, 0), (9, 0)],
    tops: &[(0, 0), (1, 0), (17, 0), (8, 0), (10, 0), (11, 0)],
    cheeks: 1,
};
const RETRO: Old = Old {
    shapes: 4,
    soft: true,
    faces: &[(2, 0), (3, 0), (5, 0), (11, 0), (10, 0)],
    tops: &[(1, 0), (2, 0), (12, 0), (0, 0)],
    cheeks: 0,
};

impl Family {
    pub const ALL: [Self; 4] = [Self::Jelly, Self::Bubble, Self::Capsule, Self::Retro];

    const fn letter(self) -> &'static str {
        match self {
            Self::Bubble => "a",
            Self::Capsule => "b",
            Self::Retro => "c",
            Self::Jelly => "d",
        }
    }

    fn of(letter: &str) -> Option<Self> {
        Some(match letter {
            "a" => Self::Bubble,
            "b" => Self::Capsule,
            "c" => Self::Retro,
            "d" => Self::Jelly,
            _ => return None,
        })
    }

    const fn old(self) -> Old {
        match self {
            Self::Jelly => JELLY,
            Self::Bubble => BUBBLE,
            Self::Capsule => CAPSULE,
            Self::Retro => RETRO,
        }
    }
}

impl Robot {
    /// The one that a profile names, when it names one.
    pub fn parse(avatar: &str) -> Option<Self> {
        let (letter, numbers) = avatar.strip_prefix("bot:")?.split_once('.')?;
        let family = Family::of(letter)?;
        let digits = |part: &str| (1..=2).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit());
        let number = |part: &str| digits(part).then(|| part.parse().ok()).flatten();
        let numbers = numbers.split('.').map(number).collect::<Option<Vec<u8>>>()?;
        match *numbers {
            [shape, color, face, top] => Some(Self::old(family, [shape, color, face, top].map(usize::from))),
            [shape, color, eyes, top, mouth, cheeks, gear] => {
                let mut robot = Self { family, shape, color, eyes, mouth, top, cheeks, gear };
                // One from a build that has more parts wears those this one has.
                for part in Part::ALL {
                    *robot.part(part) %= part.many();
                }
                Some(robot)
            }
            _ => None,
        }
    }

    /// The one that an id draws.
    pub fn drawn(id: &str) -> Self {
        let mut hash = 2_166_136_261;
        for letter in id.chars() {
            hash = (hash ^ u32::from(letter)).wrapping_mul(16_777_619);
        }
        let old = Family::Jelly.old();
        let picks = [usize::from(old.shapes), 9, old.faces.len(), old.tops.len()].map(|many| {
            hash = (hash ^ (hash >> 13)).wrapping_mul(1_274_126_177);
            hash.cast_signed().unsigned_abs() as usize % many
        });
        Self::old(Family::Jelly, picks)
    }

    /// Another one of the same family. Eyes that turn are a failure to who sees them, and most wear nothing more.
    pub fn another(self) -> Self {
        let id = api::MochiId::new().to_string();
        let mut numbers = id.bytes().rev().map(usize::from).scan(7, |sum, byte| {
            *sum = (*sum * 31 + byte) % 9_973;
            Some(*sum)
        });
        let mut other = self;
        for part in Part::ALL {
            let many = part.many();
            let pool: Vec<u8> = match part {
                Part::Eyes => (0..many).filter(|eyes| *eyes != DIZZY).collect(),
                Part::Cheeks => vec![0, 1, 1, 1, 2, 3],
                Part::Gear => vec![0, 0, 0, 0, 0, 1, 2, 3, 4],
                Part::Shape | Part::Color | Part::Mouth | Part::Top => (0..many).collect(),
            };
            *other.part(part) = pool[numbers.next().unwrap_or_default() % pool.len()];
        }
        other
    }

    /// What a profile names it by.
    pub fn code(self) -> String {
        let Self { family, shape, color, eyes, mouth, top, cheeks, gear } = self;
        format!("bot:{}.{shape}.{color}.{eyes}.{top}.{mouth}.{cheeks}.{gear}", family.letter())
    }

    /// The number of one of its parts.
    pub const fn part(&mut self, part: Part) -> &mut u8 {
        match part {
            Part::Shape => &mut self.shape,
            Part::Color => &mut self.color,
            Part::Eyes => &mut self.eyes,
            Part::Mouth => &mut self.mouth,
            Part::Top => &mut self.top,
            Part::Cheeks => &mut self.cheeks,
            Part::Gear => &mut self.gear,
        }
    }

    fn old(family: Family, [shape, color, face, top]: [usize; 4]) -> Self {
        let old = family.old();
        let (eyes, mouth) = old.faces[face % old.faces.len()];
        let (top, gear) = old.tops[top % old.tops.len()];
        let color = (color % 9) as u8 + if old.soft { SOFT } else { 0 };
        Self { family, shape: shape as u8 % old.shapes, color, eyes, mouth, top, cheeks: old.cheeks, gear }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(robot: Robot) -> [u8; 7] {
        [robot.shape, robot.color, robot.eyes, robot.top, robot.mouth, robot.cheeks, robot.gear]
    }

    #[test]
    fn another_robot_may_wear_any_part() {
        let mut last = Robot::drawn("Ada");
        let mut most = [0; 7];
        for _ in 0..2000 {
            last = last.another();
            assert_eq!(Robot::parse(&last.code()), Some(last));
            assert!(last.family == Family::Jelly && last.eyes != DIZZY);
            most = std::array::from_fn(|nth| most[nth].max(numbers(last)[nth]));
        }
        assert_eq!(most, [5, 17, 15, 17, 11, 3, 4]);
    }

    /// The answers are those of `robots.ts`.
    #[test]
    fn a_robot_is_the_one_the_other_windows_draw() {
        for (id, expected) in [
            ("agt_1", [3, 2, 5, 3, 3, 1, 0]),
            ("0193b0c2-7a1e-7cc3-98c4-dc0c0c07398f", [5, 1, 1, 7, 2, 1, 0]),
            ("mochi_été", [3, 4, 6, 7, 2, 1, 0]),
        ] {
            assert_eq!(numbers(Robot::drawn(id)), expected, "{id}");
        }
        for (code, family, expected) in [
            ("bot:a.5.3.7.4", Family::Bubble, [1, 12, 4, 11, 0, 1, 0]),
            ("bot:c.2.8.4.2", Family::Retro, [2, 17, 10, 12, 0, 0, 0]),
            ("bot:b.9.44.17.19.13.5.6", Family::Capsule, [3, 8, 1, 1, 1, 1, 1]),
        ] {
            let robot = Robot::parse(code).unwrap();
            assert_eq!((robot.family, numbers(robot)), (family, expected), "{code}");
        }
        for other in ["", "bot:x.1.1.1.1", "bot:a.1.2", "bot:a.001.1.1.1", "img:0123456789abcdef", "\u{1f98a}"] {
            assert_eq!(Robot::parse(other), None, "{other}");
        }
    }
}
