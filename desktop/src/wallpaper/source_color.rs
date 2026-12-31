// Copyright 2021 Google LLC
// SPDX-License-Identifier: Apache-2.0
// Ported to Rust from material-color-utilities (typescript/quantize and typescript/score) at commit
// bd811e4ca2ab94c4ce3cadc89c19b1820b9704b3, the one the Material library is ported from, and modified.

//! The colour Material makes a scheme from, out of the pixels of a picture. The Material library leaves
//! this part of Google's code out.

use std::collections::HashMap;

use gpui_kit_material::color::dynamic::{
    Hct,
    utils::{
        WHITE_POINT_D65, argb_from_rgb, argb_from_xyz, blue_from_argb, green_from_argb,
        lab_from_argb, red_from_argb, sanitize_degrees_int,
    },
};

const MAX_COLORS: usize = 128;

/// A colour as opaque ARGB, and how many pixels have it.
type Counted = (u32, u32);

/// The colour that stands for `pixels`, which are opaque ARGB. There is none if they are all about gray.
pub fn source_color(pixels: &[u32]) -> Option<u32> {
    best(&quantize(pixels))
}

/// The colours of `pixels`, at most [`MAX_COLORS`], and how many pixels each stands for.
fn quantize(pixels: &[u32]) -> Vec<Counted> {
    let counted = count(pixels);
    refine(&counted, &Histogram::new(&counted).colors())
}

/// Each colour once, in the order they come, with how often it is there.
fn count(pixels: &[u32]) -> Vec<Counted> {
    let mut places = HashMap::new();
    let mut counted: Vec<Counted> = Vec::new();
    for &pixel in pixels {
        let place = *places.entry(pixel).or_insert(counted.len());
        match counted.get_mut(place) {
            Some((_, count)) => *count += 1,
            None => counted.push((pixel, 1)),
        }
    }
    counted
}

/// How many bits of each channel tell the colours of the histogram apart.
const INDEX_BITS: u32 = 5;
const SIDE: usize = (1 << INDEX_BITS) + 1;

/// Sums of what is in the histogram: pixels, red, green, blue, and the squares of all three.
type Sums = [f64; 5];

/// Wu's quantizer: cuts the cube of all colours into boxes of colours that are alike.
struct Histogram(Vec<Sums>);

/// A part of the cube, from `low`, which isn't in it, to `high`, for red, green, and blue.
#[derive(Clone, Copy)]
struct Cube {
    low: [usize; 3],
    high: [usize; 3],
}

impl Cube {
    fn volume(self) -> usize {
        (0..3)
            .map(|axis| self.high[axis] - self.low[axis])
            .product()
    }
}

fn place([red, green, blue]: [usize; 3]) -> usize {
    (red * SIDE + green) * SIDE + blue
}

fn square(sums: &Sums) -> f64 {
    sums[1..4].iter().map(|sum| sum * sum).sum()
}

impl Histogram {
    /// Each place holds the sums of all that is before it in every direction.
    fn new(counted: &[Counted]) -> Self {
        let mut sums = vec![Sums::default(); SIDE * SIDE * SIDE];
        for &(color, count) in counted {
            let channels = [
                red_from_argb(color),
                green_from_argb(color),
                blue_from_argb(color),
            ];
            let at = channels.map(|channel| (channel >> (8 - INDEX_BITS)) as usize + 1);
            let count = f64::from(count);
            let [red, green, blue] = channels.map(f64::from);
            let squares = red * red + green * green + blue * blue;
            let sums = &mut sums[place(at)];
            for (sum, more) in sums.iter_mut().zip([1., red, green, blue, squares]) {
                *sum += count * more;
            }
        }
        for red in 1..SIDE {
            let mut area = [Sums::default(); SIDE];
            for green in 1..SIDE {
                let mut line = Sums::default();
                for (blue, area) in area.iter_mut().enumerate().skip(1) {
                    let before = sums[place([red - 1, green, blue])];
                    let here = &mut sums[place([red, green, blue])];
                    for part in 0..line.len() {
                        line[part] += here[part];
                        area[part] += line[part];
                        here[part] = before[part] + area[part];
                    }
                }
            }
        }
        Self(sums)
    }

    fn sums(&self, cube: Cube) -> Sums {
        let mut total = Sums::default();
        for corner in 0..8 {
            let is_low = |axis: usize| corner >> axis & 1 == 1;
            let at = [0, 1, 2].map(|axis| match is_low(axis) {
                true => cube.low[axis],
                false => cube.high[axis],
            });
            let lows = (0..3).filter(|&axis| is_low(axis)).count();
            let sign = if lows % 2 == 0 { 1. } else { -1. };
            for (total, sum) in total.iter_mut().zip(self.0[place(at)]) {
                *total += sign * sum;
            }
        }
        total
    }

    /// How different the colours in `cube` are.
    fn variance(&self, cube: Cube) -> f64 {
        if cube.volume() <= 1 {
            return 0.;
        }
        let sums = self.sums(cube);
        sums[4] - square(&sums) / sums[0]
    }

    /// `cube` in two where that sets its colours apart best, unless they are all in one place.
    fn cut(&self, cube: Cube) -> Option<(Cube, Cube)> {
        let whole = self.sums(cube);
        let mut best = (0., None);
        for axis in 0..3 {
            for at in cube.low[axis] + 1..cube.high[axis] {
                let (mut first, mut second) = (cube, cube);
                first.high[axis] = at;
                second.low[axis] = at;
                let one = self.sums(first);
                let mut other = whole;
                other.iter_mut().zip(one).for_each(|(sum, one)| *sum -= one);
                if one[0] == 0. || other[0] == 0. {
                    continue;
                }
                let apart = square(&one) / one[0] + square(&other) / other[0];
                if apart > best.0 {
                    best = (apart, Some((first, second)));
                }
            }
        }
        best.1
    }

    fn colors(&self) -> Vec<u32> {
        let all = Cube {
            low: [0; 3],
            high: [SIDE - 1; 3],
        };
        let mut cubes = vec![(all, self.variance(all))];
        while cubes.len() < MAX_COLORS {
            // The first of those that are as different.
            let mut next = 0;
            for (index, (_, variance)) in cubes.iter().enumerate() {
                if *variance > cubes[next].1 {
                    next = index;
                }
            }
            if cubes[next].1 <= 0. {
                break;
            }
            match self.cut(cubes[next].0) {
                Some((first, second)) => {
                    cubes[next] = (first, self.variance(first));
                    cubes.push((second, self.variance(second)));
                }
                None => cubes[next].1 = 0.,
            }
        }
        cubes
            .into_iter()
            .map(|(cube, _)| self.sums(cube))
            .filter(|sums| sums[0] > 0.)
            .map(|[count, red, green, blue, _]| {
                let [red, green, blue] = [red, green, blue].map(|sum| (sum / count).round() as u8);
                argb_from_rgb(red, green, blue)
            })
            .collect()
    }
}

fn distance(from: [f64; 3], to: [f64; 3]) -> f64 {
    from.iter()
        .zip(to)
        .map(|(from, to)| (from - to) * (from - to))
        .sum()
}

fn argb_from_lab([l, a, b]: [f64; 3]) -> u32 {
    let inverse = |value: f64| {
        let cube = value * value * value;
        if cube > 216. / 24389. {
            cube
        } else {
            (116. * value - 16.) / (24389. / 27.)
        }
    };
    let y = (l + 16.) / 116.;
    let [x, y, z] = [a / 500. + y, y, y - b / 200.].map(inverse);
    let [white_x, white_y, white_z] = WHITE_POINT_D65;
    argb_from_xyz(x * white_x, y * white_y, z * white_z)
}

/// Moves the colours of `clusters` to the middle of the pixels that are closest to each, as K-means
/// does, by how far apart people see them.
fn refine(counted: &[Counted], clusters: &[u32]) -> Vec<Counted> {
    const MAX_ITERATIONS: usize = 10;
    const MIN_MOVEMENT: f64 = 3.;

    let points: Vec<_> = counted
        .iter()
        .map(|&(color, count)| (lab_from_argb(color), count))
        .collect();
    let mut clusters: Vec<_> = clusters.iter().map(|&color| lab_from_argb(color)).collect();
    clusters.truncate(points.len());
    // Always the same ones, as on Android, so a picture has one colour.
    let mut random = fastrand::Rng::with_seed(0x42688);
    let mut chosen: Vec<_> = points
        .iter()
        .map(|_| random.usize(..clusters.len()))
        .collect();
    let mut counts = vec![0; clusters.len()];

    for iteration in 0..MAX_ITERATIONS {
        let between: Vec<Vec<_>> = clusters
            .iter()
            .map(|&one| clusters.iter().map(|&other| distance(one, other)).collect())
            .collect();
        let mut moved = false;
        for (&(point, _), chosen) in points.iter().zip(&mut chosen) {
            let before = distance(point, clusters[*chosen]);
            let mut closest = (before, *chosen);
            for (index, &cluster) in clusters.iter().enumerate() {
                // One that far from the chosen one can't be closer.
                if between[*chosen][index] >= 4. * before {
                    continue;
                }
                let distance = distance(point, cluster);
                if distance < closest.0 {
                    closest = (distance, index);
                }
            }
            if before.sqrt() - closest.0.sqrt() > MIN_MOVEMENT {
                *chosen = closest.1;
                moved = true;
            }
        }
        if !moved && iteration > 0 {
            break;
        }
        let mut sums = vec![[0.; 3]; clusters.len()];
        counts.fill(0);
        for (&(point, count), &chosen) in points.iter().zip(&chosen) {
            counts[chosen] += count;
            for (sum, part) in sums[chosen].iter_mut().zip(point) {
                *sum += part * f64::from(count);
            }
        }
        for ((cluster, sum), &count) in clusters.iter_mut().zip(sums).zip(&counts) {
            *cluster = match count {
                0 => [0.; 3],
                _ => sum.map(|sum| sum / f64::from(count)),
            };
        }
    }

    let mut colors: Vec<Counted> = Vec::new();
    for (cluster, count) in clusters.into_iter().zip(counts) {
        let color = argb_from_lab(cluster);
        if count > 0 && colors.iter().all(|&(other, _)| other != color) {
            colors.push((color, count));
        }
    }
    colors
}

/// Which of `colors` suits a scheme best: one that is colourful, and whose hue much of the picture has.
/// Google's code goes on to choose others that differ from it, which nothing here needs.
fn best(colors: &[Counted]) -> Option<u32> {
    const TARGET_CHROMA: f64 = 48.;
    const WEIGHT_PROPORTION: f64 = 0.7;
    const WEIGHT_CHROMA_ABOVE: f64 = 0.3;
    const WEIGHT_CHROMA_BELOW: f64 = 0.1;
    const CUTOFF_CHROMA: f64 = 5.;
    const CUTOFF_PROPORTION: f64 = 0.01;

    let total: f64 = colors.iter().map(|&(_, count)| f64::from(count)).sum();
    let colors: Vec<_> = colors
        .iter()
        .map(|&(color, count)| (Hct::from_argb(color), f64::from(count) / total))
        .collect();
    // A hue counts for those around it too.
    let mut proportions = [0.; 360];
    for (color, proportion) in &colors {
        let hue = color.hue().floor() as i32;
        for near in hue - 14..hue + 16 {
            proportions[sanitize_degrees_int(near) as usize] += proportion;
        }
    }
    let mut best: Option<(f64, u32)> = None;
    for (color, _) in colors {
        let proportion = proportions[sanitize_degrees_int(color.hue().round() as i32) as usize];
        if color.chroma() < CUTOFF_CHROMA || proportion <= CUTOFF_PROPORTION {
            continue;
        }
        let weight = match color.chroma() < TARGET_CHROMA {
            true => WEIGHT_CHROMA_BELOW,
            false => WEIGHT_CHROMA_ABOVE,
        };
        let score =
            proportion * 100. * WEIGHT_PROPORTION + (color.chroma() - TARGET_CHROMA) * weight;
        if best.is_none_or(|(highest, _)| score > highest) {
            best = Some((score, color.argb()));
        }
    }
    best.map(|(_, color)| color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    const RED: u32 = 0xffff0000;
    const GREEN: u32 = 0xff00ff00;
    const BLUE: u32 = 0xff0000ff;

    /// Those of Google's `quantizer_celebi_test.ts`.
    #[test]
    fn colors_that_are_few_stay_as_they_are() {
        let cases: [(&[u32], &[Counted]); 6] = [
            (&[RED], &[(RED, 1)]),
            (&[GREEN], &[(GREEN, 1)]),
            (&[BLUE], &[(BLUE, 1)]),
            (&[BLUE; 5], &[(BLUE, 5)]),
            (&[RED, RED, GREEN, GREEN, GREEN], &[(RED, 2), (GREEN, 3)]),
            (&[RED, GREEN, BLUE], &[(RED, 1), (GREEN, 1), (BLUE, 1)]),
        ];
        for (pixels, expected) in cases {
            let mut colors = quantize(pixels);
            colors.sort_by_key(|&(color, _)| std::cmp::Reverse(color));
            assert_eq!(colors, expected);
        }
    }

    /// Those of Google's `score_test.ts` that leave out what doesn't suit, with the first of the
    /// colours they expect.
    #[test]
    fn the_color_that_suits_best_is_the_one_google_chooses() {
        let cases: [(&[Counted], Option<u32>); 10] = [
            (&[(0xff000000, 1), (0xffffffff, 1), (BLUE, 1)], Some(BLUE)),
            (&[(RED, 1), (GREEN, 1), (BLUE, 1)], Some(RED)),
            (&[(0xff000000, 1)], None),
            (&[(0xff008772, 1), (0xff318477, 1)], Some(0xff008772)),
            (
                &[(0xff008772, 1), (0xff008587, 1), (0xff007ebc, 1)],
                Some(0xff007ebc),
            ),
            (
                &[
                    (0xffd33881, 14),
                    (0xff3205cc, 77),
                    (0xff0b48cf, 36),
                    (0xffa08f5d, 81),
                ],
                Some(0xff3205cc),
            ),
            (
                &[
                    (0xffbe94a6, 23),
                    (0xffc33fd7, 42),
                    (0xff899f36, 90),
                    (0xff94c574, 82),
                ],
                Some(0xff94c574),
            ),
            (
                &[
                    (0xff2e05ed, 23),
                    (0xff153e55, 90),
                    (0xff9ab220, 23),
                    (0xff153379, 66),
                    (0xff68bcc3, 81),
                ],
                Some(0xff2e05ed),
            ),
            (
                &[
                    (0xff206f86, 52),
                    (0xff4a620d, 96),
                    (0xfff51401, 85),
                    (0xff2b8ebf, 3),
                    (0xff277766, 59),
                ],
                Some(0xfff51401),
            ),
            (
                &[
                    (0xff8b1d99, 54),
                    (0xff27effe, 43),
                    (0xff6f558d, 2),
                    (0xff77fdf2, 78),
                ],
                Some(0xff27effe),
            ),
        ];
        for (colors, expected) in cases {
            assert_eq!(best(colors), expected, "{colors:x?}");
        }
    }

    #[test]
    fn much_of_a_color_wins_over_gray() {
        let sky = |index: u32| argb_from_rgb(40, 90, 180 + (index % 40) as u8);
        let gray = |index: u32| {
            let light = (index % 200) as u8;
            argb_from_rgb(light, light, light)
        };
        let pixels: Vec<_> = (0..4000).map(sky).chain((0..8000).map(gray)).collect();
        let hue = Hct::from_argb(source_color(&pixels).unwrap()).hue();
        assert!((250. ..290.).contains(&hue), "{hue}");
        let grays: Vec<_> = (0..8000).map(gray).collect();
        assert_eq!(source_color(&grays), None);
        assert_eq!(source_color(&[]), None);
    }
}
