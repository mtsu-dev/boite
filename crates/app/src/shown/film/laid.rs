//! The points of a picture as a system gives them, put as they are drawn: in the order of the colours that the window has,
//! and never more than twice as large as they show, since one made smaller than it shows would be blurred.
#![cfg_attr(not(windows), allow(dead_code, reason = "the other systems give them so by themselves"))]

/// Lays the lines of a picture in blue, green, red and nothing: `line` gives each, from the top. One that is still more
/// than twice as large as it shows is made smaller by whole steps, each point the middle of those it stands for.
pub fn lay<'a>(line: impl Fn(usize) -> &'a [u8], [wide, tall]: [usize; 2], most: usize) -> ([usize; 2], Vec<u8>) {
    let step = (wide.max(tall) / most.max(1)).max(1);
    let small = [(wide / step).max(1), (tall / step).max(1)];
    let mut flat = Vec::with_capacity(small[0] * small[1] * 4);
    for y in 0..small[1] {
        if step == 1 {
            flat.extend(line(y).as_chunks::<4>().0.iter().flat_map(|point| [point[2], point[1], point[0], 255]));
            continue;
        }
        let lines: Vec<_> = (y * step..((y + 1) * step).min(tall)).map(&line).collect();
        for x in 0..small[0] {
            let (from, to) = (x * step * 4, ((x + 1) * step).min(wide) * 4);
            let (mut sum, mut count) = ([0_u32; 3], 0);
            for point in lines.iter().flat_map(|line| line[from..to].as_chunks::<4>().0) {
                for (sum, part) in sum.iter_mut().zip([point[2], point[1], point[0]]) {
                    *sum += u32::from(part);
                }
                count += 1;
            }
            flat.extend(sum.map(|sum| (sum / count.max(1)) as u8).into_iter().chain([255]));
        }
    }
    (small, flat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_film_has_the_colours_of_the_window() {
        let lines: [[u8; 8]; 2] = [[1, 2, 3, 9, 4, 5, 6, 9], [7, 8, 9, 0, 10, 11, 12, 0]];
        let (size, all) = lay(|line| &lines[line], [2, 2], 9);
        assert_eq!(size, [2, 2]);
        assert_eq!(all, [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255]);
    }

    #[test]
    fn a_large_film_comes_as_small_as_it_shows() {
        let line: Vec<u8> = (0..40_u8).flat_map(|x| [0, 0, x, 9]).collect();
        let (size, all) = lay(|_| &line, [40, 8], 10);
        assert_eq!(size, [10, 2]);
        assert_eq!(&all[..8], &[1, 0, 0, 255, 5, 0, 0, 255], "each point is the middle of sixteen");
    }
}
