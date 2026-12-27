//! How the window says when something was, and how long it took.

use crate::{texts::Text, words::Words};
use api::turns::TurnStatus;
use chrono::{DateTime, Datelike, Days, Local};

impl Words {
    /// A length of time, such as `4m 41s`. Its spaces do not break.
    pub fn lasted(&self, seconds: f32) -> String {
        let seconds = seconds.max(0.0) as u32;
        let (hours, minutes, rest) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
        match (hours, minutes) {
            (0, 0) => self.either(format!("{rest}s"), format!("{rest}\u{a0}s")),
            (0, _) => {
                self.either(format!("{minutes}m\u{a0}{rest:02}s"), format!("{minutes}\u{a0}min\u{a0}{rest:02}\u{a0}s"))
            }
            _ => self.either(format!("{hours}h\u{a0}{minutes:02}m"), format!("{hours}\u{a0}h\u{a0}{minutes:02}")),
        }
    }

    /// A round moment on a ruler.
    pub fn minutes(&self, seconds: f32) -> String {
        match (seconds as u32 / 3600, seconds as u32 % 3600 / 60) {
            (0, minutes) => self.either(format!("{minutes}m"), format!("{minutes}\u{a0}min")),
            (hours, 0) => self.either(format!("{hours}h"), format!("{hours}\u{a0}h")),
            _ => self.lasted(seconds),
        }
    }

    /// When in a turn something began.
    pub fn since(&self, seconds: f32) -> String {
        let time = self.lasted(seconds);
        self.either(format!("at {time}"), format!("à {time}"))
    }

    pub fn done_in(&self, seconds: f32) -> String {
        let time = self.lasted(seconds);
        self.either(format!("Done in {time}"), format!("Terminé en {time}"))
    }

    /// How long something took.
    pub fn within(&self, seconds: f32) -> String {
        let time = self.lasted(seconds);
        self.either(format!("in {time}"), format!("en {time}"))
    }

    /// How long a turn worked, or how long until it was stopped.
    pub fn worked(&self, status: TurnStatus, seconds: f32) -> String {
        let time = self.lasted(seconds);
        match status {
            TurnStatus::Stopped => self.either(format!("Stopped after {time}"), format!("Arrêté après {time}")),
            TurnStatus::Queued | TurnStatus::Running | TurnStatus::Done | TurnStatus::Error => {
                self.either(format!("Worked for {time}"), format!("A travaillé {time}"))
            }
        }
    }

    /// When and how a turn ended.
    pub fn ended(&self, status: TurnStatus, at: api::Time) -> String {
        let (english, french) = match status {
            TurnStatus::Queued | TurnStatus::Running | TurnStatus::Done => ("done", "fini à"),
            TurnStatus::Error => ("failed", "échec à"),
            // The words before it say that it was stopped.
            TurnStatus::Stopped => return self.moment(at),
        };
        format!("{} {}", if self.french { french } else { english }, self.moment(at))
    }

    /// The name of a day, seen from today.
    pub fn day(&self, at: api::Time) -> String {
        let (at, today) = (local(at), Local::now().date_naive());
        if at.date_naive() == today {
            return self.either("Today".into(), "Aujourd'hui".into());
        }
        if Some(at.date_naive()) == today.checked_sub_days(Days::new(1)) {
            return self.either("Yesterday".into(), "Hier".into());
        }
        self.date(at)
    }

    /// The same of a day that is far.
    pub fn date(&self, at: DateTime<Local>) -> String {
        let year = if at.year() == Local::now().year() { String::new() } else { format!(" {}", at.year()) };
        let (day, month) = (at.weekday().num_days_from_monday() as usize, at.month0() as usize);
        self.either(
            format!("{} {} {}{year}", DAYS[day], MONTHS[month], at.day()),
            format!("{} {} {}{year}", JOURS[day], at.day(), MOIS[month]),
        )
    }

    /// A day under a chart: its name when there are few of them, else its place in the month.
    pub fn short_day(&self, at: api::Time, named: bool) -> String {
        let at = local(at);
        let (day, month) = (at.weekday().num_days_from_monday() as usize, at.month0() as usize);
        if named {
            return if self.french { JOURS } else { DAYS }[day].into();
        }
        self.either(format!("{} {}", MONTHS[month], at.day()), format!("{} {}", at.day(), MOIS[month]))
    }

    /// The time on a clock.
    pub fn clock(&self, at: api::Time) -> String {
        self.time(&local(at))
    }

    /// The time of a message, with its day when it is not of today.
    pub fn moment(&self, at: api::Time) -> String {
        let (at, time) = (local(at), self.clock(at));
        let day = at.weekday().num_days_from_monday() as usize;
        match (at.date_naive() == Local::now().date_naive(), self.french) {
            (true, _) => time,
            (false, false) => format!("{} {time}", DAYS[day]),
            (false, true) => format!("{} {time}", JOURS[day]),
        }
    }

    /// When a conversation that was put off comes back.
    pub fn back(&self, at: api::Time) -> String {
        self.fill(Text("Back {}", "De retour {}"), self.due(at))
    }

    /// A time to come: today and tomorrow are said by their names, and a day further than its name by its date.
    pub fn due(&self, at: api::Time) -> String {
        let then = local(at);
        let day = match (then.date_naive() - Local::now().date_naive()).num_days() {
            0 => ("today at", "aujourd’hui à"),
            1 => ("tomorrow at", "demain à"),
            2..=6 => return self.moment(at),
            _ => return format!("{} {}", self.date(then), self.time(&then)),
        };
        let time = self.time(&then);
        self.either(format!("{} {time}", day.0), format!("{} {time}", day.1))
    }

    /// How long ago, in the few letters a row has room for.
    pub fn ago(&self, at: api::Time) -> String {
        let minutes = (api::Time::now().0 - at.0) / 60_000;
        match minutes {
            ..1 => self.say(Text("now", "à l'instant")).into(),
            1..60 => self.either(format!("{minutes}m"), format!("{minutes} min")),
            60..1440 => self.either(format!("{}h", minutes / 60), format!("{} h", minutes / 60)),
            1440..2880 => self.either("1d".into(), "hier".into()),
            _ => self.either(format!("{}d", minutes / 1440), format!("{} j", minutes / 1440)),
        }
    }

    /// How long ago, in a sentence, or which day.
    pub fn past(&self, at: api::Time) -> String {
        match api::Time::now().0 - at.0 {
            ..60_000 => self.ago(at),
            60_000..86_400_000 => self.fill(AGO, self.ago(at)),
            _ => self.short_day(at, false),
        }
    }

    /// When a conversation that its plan stopped goes on by itself, and in how long.
    pub fn goes_on(&self, at: api::Time) -> String {
        let (time, wait) = (self.moment(at), self.wait(at));
        self.either(
            format!("Resumes at {time}, once the limit is reset, in {wait}."),
            format!("Reprise à {time}, une fois la limite réinitialisée, dans {wait}."),
        )
    }

    pub fn is_back(&self, at: api::Time) -> String {
        let (time, wait) = (self.moment(at), self.wait(at));
        self.either(format!("Reset at {time}, in {wait}."), format!("Réinitialisée à {time}, dans {wait}."))
    }

    /// How long until then, to the minute.
    fn wait(&self, at: api::Time) -> String {
        let minutes = ((at.0 - api::Time::now().0).max(0) + 59_999) / 60_000;
        match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
            (0, 0, minutes) => format!("{minutes} min"),
            (0, hours, minutes) => format!("{hours} h {minutes:02}"),
            (days, hours, _) => self.either(format!("{days} d {hours} h"), format!("{days} j {hours} h")),
        }
    }
}

const AGO: Text = Text("{} ago", "il y a {}");
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const JOURS: [&str; 7] = ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MOIS: [&str; 12] =
    ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];

pub fn local(at: api::Time) -> DateTime<Local> {
    DateTime::from_timestamp_millis(at.0).unwrap_or_default().with_timezone(&Local)
}

/// How long something has gone on, as the interface writes it in each language.
pub fn elapsed(words: &Words, from: api::Time, to: api::Time) -> String {
    let seconds = (to.0 - from.0).max(0) / 1000;
    let (minutes, hours) = (seconds / 60, seconds / 3600);
    let (english, french) = match seconds {
        ..60 => (format!("{seconds}s"), format!("{seconds} s")),
        60..3600 => (format!("{minutes}m {:02}s", seconds % 60), format!("{minutes} min {:02} s", seconds % 60)),
        3600..86400 => (format!("{hours}h {:02}m", minutes % 60), format!("{hours} h {:02}", minutes % 60)),
        _ => (format!("{}d {:02}h", hours / 24, hours % 24), format!("{} j {:02} h", hours / 24, hours % 24)),
    };
    words.either(english, french)
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::Time;

    #[test]
    fn a_turn_says_how_long_it_took() {
        let said = |words: &str| [9.0, 202.4, 300.0, 3960.0].map(|seconds| Words::of(words).lasted(seconds));
        assert_eq!(said("en"), ["9s", "3m\u{a0}22s", "5m\u{a0}00s", "1h\u{a0}06m"]);
        assert_eq!(
            said("fr"),
            ["9\u{a0}s", "3\u{a0}min\u{a0}22\u{a0}s", "5\u{a0}min\u{a0}00\u{a0}s", "1\u{a0}h\u{a0}06"]
        );
    }

    #[test]
    fn times_are_said_shortly_and_in_the_language_of_the_system() {
        let (english, french) = (Words::of("en_GB"), Words::of("fr-FR"));
        assert_eq!(elapsed(english, Time(0), Time(281_000)), "4m 41s");
        assert_eq!(elapsed(french, Time(0), Time(7_380_000)), "2 h 03");
        assert_eq!(elapsed(english, Time(5000), Time(0)), "0s", "clocks can disagree");
        assert_eq!(english.ago(Time(Time::now().0 - 7_200_000)), "2h");
        assert_eq!(french.ago(Time::now()), "à l'instant");
        assert_eq!((english.day(Time::now()), french.day(Time::now())), ("Today".into(), "Aujourd'hui".into()));
    }
}
