//! What is behind someone, blurred before anything leaves this computer. A small network says which
//! pixels are of a person. It runs here, on one thread.

use crate::picture::{self, Colours};
use moq_video::{Frame, I420, Surface};
use rten::{Model, RunOptions, ThreadPool};
use rten_tensor::{NdTensor, prelude::*};
use std::sync::Arc;

const MODEL: &[u8] = include_bytes!("../../assets/people.onnx");
/// The size of its pictures.
const SEEN: (usize, usize) = (256, 144);
/// Lines of what is blurred: little is left to see, and little to compute.
const COARSE: usize = 72;
/// Around each pixel of these lines, and how many times: near enough to a true blur.
const RADIUS: usize = 2;
const PASSES: usize = 3;
/// How sure the network is from where one starts to be seen, and is seen whole.
const EDGE: (f32, f32) = (0.3, 0.75);
/// How much of the former answer stays, for the edges not to tremble.
const KEPT: f32 = 0.35;

pub struct Backdrop {
    model: Model,
    pool: Arc<ThreadPool>,
    /// From 0, behind, to 1, a person.
    mask: Option<Vec<f32>>,
    turn: u32,
}

impl Backdrop {
    pub fn new() -> Result<Self, String> {
        let model = Model::load_static_slice(MODEL).map_err(|e| e.to_string())?;
        Ok(Self { model, pool: Arc::new(ThreadPool::with_num_threads(1)), mask: None, turn: 0 })
    }

    /// The same picture, no larger than `most`, with only people left sharp.
    pub fn hide(&mut self, frame: &Frame, most: (u32, u32)) -> Result<Frame, String> {
        let size = picture::fit((frame.size().width, frame.size().height), most);
        let color = frame.surface.color();
        let planar = picture::planar(frame, size).map_err(|e| e.to_string())?;
        // People move less between two pictures than the network is wrong.
        if self.mask.is_none() || self.turn.is_multiple_of(2) {
            self.look(frame)?;
        }
        self.turn = self.turn.wrapping_add(1);
        let mask = self.mask.as_deref().unwrap_or_default();
        let color = planar.color().or(color);
        let data = blurred(planar.data(), (size.0 as usize, size.1 as usize), mask);
        let hidden = I420::new(moq_video::Size::new(size.0, size.1), data).map_err(|e| e.to_string())?;
        let hidden = match color {
            Some(color) => hidden.with_color(color),
            None => hidden,
        };
        Ok(Frame::new(frame.timestamp, Surface::I420(hidden)))
    }

    fn look(&mut self, frame: &Frame) -> Result<(), String> {
        let size = (SEEN.0 as u32, SEEN.1 as u32);
        let small = picture::planar(frame, size).map_err(|e| e.to_string())?;
        let from = (frame.size().width, frame.size().height);
        let colours = Colours::of(small.color().or_else(|| frame.surface.color()), from);
        let image = picture::image(small.data(), size, colours, 0).ok_or("an impossible picture")?;
        // By colour, then line, then column. Ours are blue first.
        let pixel = |[_, colour, y, x]: [usize; 4]| f32::from(image.pixels[(y * SEEN.0 + x) * 4 + 2 - colour]) / 255.0;
        let input = NdTensor::from_fn([1, 3, SEEN.1, SEEN.0], pixel);
        let options = RunOptions::default().with_thread_pool(Some(self.pool.clone()));
        let output = self.model.run_one(input.view().into(), Some(options)).map_err(|e| e.to_string())?;
        let output: NdTensor<f32, 4> = output.try_into().map_err(|_| "an unexpected answer")?;
        let new = output.iter().map(|sure| ((sure - EDGE.0) / (EDGE.1 - EDGE.0)).clamp(0.0, 1.0));
        match &mut self.mask {
            Some(mask) => mask.iter_mut().zip(new).for_each(|(old, new)| *old = *old * KEPT + new * (1.0 - KEPT)),
            None => self.mask = Some(new.collect()),
        }
        if self.mask.as_ref().is_none_or(|mask| mask.len() != SEEN.0 * SEEN.1) {
            return Err("an answer of an unexpected size".into());
        }
        Ok(())
    }
}

/// A plane of numbers.
struct Plane {
    width: usize,
    height: usize,
    data: Vec<f32>,
}

impl Plane {
    /// The average of each part of a larger one.
    fn shrunk(from: &[u8], (width, height): (usize, usize), to: (usize, usize)) -> Self {
        let edges = |i: usize, from: usize, to: usize| (i * from / to, ((i + 1) * from / to).max(i * from / to + 1));
        let mut data = Vec::with_capacity(to.0 * to.1);
        for y in 0..to.1 {
            let (top, bottom) = edges(y, height, to.1);
            for x in 0..to.0 {
                let (left, right) = edges(x, width, to.0);
                let sum: u32 = (top..bottom)
                    .map(|y| from[y * width + left..y * width + right].iter().map(|v| u32::from(*v)).sum::<u32>())
                    .sum();
                data.push(sum as f32 / ((bottom - top) * (right - left)) as f32);
            }
        }
        Self { width: to.0, height: to.1, data }
    }

    fn blur(&mut self) {
        let (width, height) = (self.width, self.height);
        let mut line = vec![0.0; width.max(height)];
        for _ in 0..PASSES {
            for y in 0..height {
                average(&mut self.data, y * width, 1, &mut line[..width]);
            }
            for x in 0..width {
                average(&mut self.data, x, width, &mut line[..height]);
            }
        }
    }
}

/// Where a number of something larger comes from: two neighbours, and how far between them.
fn place(i: usize, from: usize, to: usize) -> (usize, usize, f32) {
    let at = ((i as f32 + 0.5) * from as f32 / to as f32 - 0.5).clamp(0.0, (from - 1) as f32);
    let first = at as usize;
    (first, (first + 1).min(from - 1), at - first as f32)
}

/// A plane read line by line as if it was larger. Going down, the same two lines of it serve many
/// times: they are only made wider once.
struct Larger<'a> {
    plane: &'a Plane,
    height: usize,
    columns: Vec<(usize, usize, f32)>,
    wide: [(usize, Vec<f32>); 2],
}

impl<'a> Larger<'a> {
    fn new(plane: &'a Plane, (width, height): (usize, usize)) -> Self {
        let columns = (0..width).map(|x| place(x, plane.width, width)).collect();
        Self { plane, height, columns, wide: [(usize::MAX, vec![0.0; width]), (usize::MAX, vec![0.0; width])] }
    }

    fn line(&mut self, y: usize, out: &mut [f32]) {
        let (above, below, down) = place(y, self.plane.height, self.height);
        if self.wide[1].0 == above {
            self.wide.swap(0, 1);
        }
        for (row, (known, wide)) in [above, below].into_iter().zip(&mut self.wide) {
            if *known != row {
                *known = row;
                let from = &self.plane.data[row * self.plane.width..][..self.plane.width];
                for (wide, (left, right, along)) in wide.iter_mut().zip(&self.columns) {
                    *wide = from[*left] + (from[*right] - from[*left]) * along;
                }
            }
        }
        let [(_, above), (_, below)] = &self.wide;
        for ((out, above), below) in out.iter_mut().zip(above).zip(below) {
            *out = above + (below - above) * down;
        }
    }
}

/// Each number of a line becomes the average of those around it.
fn average(data: &mut [f32], start: usize, step: usize, line: &mut [f32]) {
    let count = line.len();
    for (i, line) in line.iter_mut().enumerate() {
        *line = data[start + i * step];
    }
    for i in 0..count {
        let around = &line[i.saturating_sub(RADIUS)..(i + RADIUS + 1).min(count)];
        data[start + i * step] = around.iter().sum::<f32>() / around.len() as f32;
    }
}

/// The planes of a picture, blurred where `mask` is low.
fn blurred(planar: &[u8], (width, height): (usize, usize), mask: &[f32]) -> Vec<u8> {
    let mask = Plane { width: SEEN.0, height: SEEN.1, data: mask.to_vec() };
    let coarse = ((width * COARSE / height).max(1), COARSE.min(height / 2));
    // People leave no halo around them: they count for nothing in what is blurred.
    let mut line = vec![0.0; coarse.0];
    let mut behind = Plane { width: coarse.0, height: coarse.1, data: Vec::with_capacity(coarse.0 * coarse.1) };
    let mut small = Larger::new(&mask, coarse);
    for y in 0..coarse.1 {
        small.line(y, &mut line);
        behind.data.extend(line.iter().map(|person| (1.0 - person).max(0.001)));
    }
    let mut share = Plane { data: behind.data.clone(), ..behind };
    share.blur();
    let mut out = vec![0; planar.len()];
    let (luma, half) = (width * height, (width / 2, height / 2));
    let chroma = half.0 * half.1;
    for (start, size) in [(0, (width, height)), (luma, half), (luma + chroma, half)] {
        let length = size.0 * size.1;
        let from = &planar[start..start + length];
        let mut plane = Plane::shrunk(from, size, coarse);
        plane.data.iter_mut().zip(&behind.data).for_each(|(value, weight)| *value *= weight);
        plane.blur();
        plane.data.iter_mut().zip(&share.data).for_each(|(value, weight)| *value /= weight);
        let (mut back, mut person) = (vec![0.0; size.0], vec![0.0; size.0]);
        let (mut backs, mut people) = (Larger::new(&plane, size), Larger::new(&mask, size));
        let lines = out[start..start + length].chunks_exact_mut(size.0).zip(from.chunks_exact(size.0));
        for (y, (out, from)) in lines.enumerate() {
            backs.line(y, &mut back);
            people.line(y, &mut person);
            for (((out, from), back), person) in out.iter_mut().zip(from).zip(&back).zip(&person) {
                *out = (back + (f32::from(*from) - back) * person + 0.5) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use moq_video::Color;

    fn stripes(size: (usize, usize)) -> Vec<u8> {
        let luma = (0..size.0 * size.1).map(|i| if (i % size.0 / 4).is_multiple_of(2) { 40 } else { 200 });
        luma.chain(std::iter::repeat_n(90, size.0 * size.1 / 4))
            .chain(std::iter::repeat_n(160, size.0 * size.1 / 4))
            .collect()
    }

    #[test]
    fn only_what_is_behind_is_blurred() {
        let size = (640, 360);
        let planar = stripes(size);
        // Someone in the left half.
        let mask: Vec<f32> = (0..SEEN.0 * SEEN.1).map(|i| f32::from(u8::from(i % SEEN.0 < SEEN.0 / 2))).collect();
        let hidden = blurred(&planar, size, &mask);
        assert_eq!(hidden.len(), planar.len());
        let line = |y: usize, x: std::ops::Range<usize>| &hidden[y * size.0..][x];
        assert_eq!(line(180, 0..300), &planar[180 * size.0..][..300], "a person is not touched");
        let (low, high) = (line(180, 360..640).iter().min().unwrap(), line(180, 360..640).iter().max().unwrap());
        assert!(high - low < 12 && (100..140).contains(low), "{low} {high}");
        // Of one colour, which stays the same.
        assert!(hidden[640 * 360..640 * 360 * 5 / 4].iter().all(|v| v.abs_diff(90) <= 1));
        assert!(hidden[640 * 360 * 5 / 4..].iter().all(|v| v.abs_diff(160) <= 1));
    }

    #[test]
    fn nobody_leaves_everything_blurred() {
        let mut backdrop = Backdrop::new().unwrap();
        let (width, height) = (1280, 720);
        let planar =
            I420::new(moq_video::Size::new(width, height), stripes((width as usize, height as usize))).unwrap();
        let frame = picture::frame(planar.with_color(Color::BT709), 7).unwrap();
        let hidden = backdrop.hide(&frame, (640, 480)).unwrap();
        assert_eq!((hidden.size().width, hidden.size().height), (640, 360));
        assert_eq!(hidden.surface.color(), Some(Color::BT709));
        let data = hidden.surface.to_i420().unwrap().into_owned().into_data();
        let middle = &data[180 * 640..][..640];
        let (low, high) = (middle.iter().min().unwrap(), middle.iter().max().unwrap());
        assert!(high - low < 30, "{low} {high}");
        backdrop.hide(&frame, (640, 480)).unwrap();
    }
}
