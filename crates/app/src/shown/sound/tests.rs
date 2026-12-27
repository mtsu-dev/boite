use super::{line::clock, *};

#[test]
fn a_piece_goes_at_the_rate_of_the_speakers() {
    let piece: Vec<_> = (0..441).map(|at| [at as f32, -(at as f32)]).collect();
    let (mut to, mut step) = (VecDeque::new(), 0.0);
    for _ in 0..100 {
        stretch(&piece, 44_100.0 / 48_000.0, &mut step, &mut to);
    }
    assert!((to.len() as i64 - 48_000).abs() <= 1, "{}", to.len());
    assert!((to[2][0] - 1.8375).abs() < 1e-3 && to[2][1] == -to[2][0]);
}

#[test]
fn a_time_is_written_as_on_a_clock() {
    assert_eq!([0.0, 9.9, 75.0, 3725.0].map(clock), ["0:00", "0:09", "1:15", "1:02:05"]);
}

/// Some seconds of nothing at a rate, in 8 bits.
fn silence(rate: u32) -> Vec<u8> {
    let size = 400_000_u32;
    let mut file = [&b"RIFF"[..], &(size + 36).to_le_bytes(), b"WAVEfmt ", &16_u32.to_le_bytes()].concat();
    file.extend([1_u16, 1].iter().flat_map(|field| field.to_le_bytes()));
    file.extend([rate, rate].iter().flat_map(|field| field.to_le_bytes()));
    file.extend([1_u16, 8].iter().flat_map(|field| field.to_le_bytes()));
    file.extend([&b"data"[..], &size.to_le_bytes()].concat());
    file.extend(vec![128; size as usize]);
    file
}

#[test]
fn a_sound_without_a_rate_is_not_heard() {
    let at = Shared::default();
    for rate in [0, 1, 4_000_000_000] {
        // It ends by itself: who asked is still there.
        let (_asks, asked) = channel();
        let told = whole(|| hear(silence(rate), 0.0, &asked, &at, &mut || Some(Out::nowhere())));
        assert_eq!(told.unwrap_err().0, UNREAD.0, "{rate}");
    }
}

#[test]
fn a_sound_goes_on_where_it_was_when_its_speaker_goes() {
    let (asks, asked) = channel();
    let at = Shared::default();
    at.lock().is_on = true;
    let mut seconds = Vec::new();
    let told = {
        let (seen, seconds) = (at.clone(), &mut seconds);
        let mut asks = Some(asks);
        let mut open = move || {
            seconds.push(seen.lock().second);
            let mut out = Out::nowhere();
            if seconds.len() == 1 {
                // It worked for a while.
                out.opened = Instant::now().checked_sub(BRIEF * 2)?;
            } else {
                asks = None;
            }
            out.lost.store(asks.is_some(), Ordering::Relaxed);
            Some(out)
        };
        hear(silence(8_000), 12.0, &asked, &at, &mut open)
    };
    assert!(told.is_ok());
    assert!(seconds.len() == 2 && (12.0..13.0).contains(&seconds[1]), "{seconds:?}");

    let (_asks, asked) = channel();
    let mut broken = || {
        let out = Out::nowhere();
        out.lost.store(true, Ordering::Relaxed);
        Some(out)
    };
    assert_eq!(hear(silence(8_000), 0.0, &asked, &at, &mut broken).unwrap_err().0, SILENT.0);
}
