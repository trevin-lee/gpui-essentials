//! The boxes a view painted, put back together from the pieces GPUI draws them in.
//!
//! GPUI 0.3 draws a rounded or bordered box as five quads with the box's bounds: its inside,
//! with no border or corners and its mask cut to the inside, and four strips round it, each the
//! box with its mask cut to the strip. A plain border (square corners, solid, opaque) draws its
//! strips as fills of the border's colour instead.

use gpui::{Background, Bounds, Corners, Edges, Quad, ScaledPixels};

/// Each box painted, once, in the order first drawn: its border and corners as painted, and its
/// mask the part of it shown.
pub fn whole(quads: &[Quad]) -> Vec<Quad> {
    // Pieces with the same bounds and fill are one box.
    let mut boxes: Vec<(Quad, Vec<Bounds<ScaledPixels>>)> = Vec::new();
    for q in quads {
        match boxes
            .iter_mut()
            .find(|(b, _)| b.bounds == q.bounds && b.background == q.background)
        {
            Some((b, masks)) => {
                if plain(b) && !plain(q) {
                    b.corner_radii = q.corner_radii;
                    b.border_widths = q.border_widths;
                    b.border_color = q.border_color;
                    b.border_style = q.border_style;
                }
                b.content_mask.bounds = b.content_mask.bounds.join(&q.content_mask.bounds);
                masks.push(q.content_mask.bounds);
            }
            None => boxes.push((*q, vec![q.content_mask.bounds])),
        }
    }
    // A plain border's strips: fills of the border's colour round the box's edge, none over its
    // middle. They go back on the box they frame (or on an unfilled box, when none is filled).
    let mut frames = Vec::new();
    for (i, (b, masks)) in boxes.iter().enumerate() {
        let middle = b.bounds.center();
        if plain(b) && masks.len() > 1 && !masks.iter().any(|m| m.contains(&middle)) {
            frames.push(i);
        }
    }
    for &i in frames.iter().rev() {
        let (frame, masks) = boxes.remove(i);
        let widths = widths(frame.bounds, &masks);
        let color = frame.background.as_solid().unwrap_or_default();
        let framed = boxes
            .iter()
            .position(|(b, _)| b.bounds == frame.bounds && plain(b));
        let at = framed.unwrap_or_else(|| {
            let unfilled = Quad {
                background: Background::default(),
                ..frame
            };
            boxes.insert(i, (unfilled, Vec::new()));
            i
        });
        let b = &mut boxes[at].0;
        b.border_widths = widths;
        b.border_color = color;
        b.content_mask.bounds = b.content_mask.bounds.join(&frame.content_mask.bounds);
    }
    boxes.into_iter().map(|(b, _)| b).collect()
}

/// No border and square corners: a box's inside, a plain border's strip, or a plain fill.
fn plain(q: &Quad) -> bool {
    q.border_widths == Edges::default() && q.corner_radii == Corners::default()
}

/// A plain border's widths, from its strips: the top and bottom ones span the box, the left and
/// right ones fit between them.
fn widths(outer: Bounds<ScaledPixels>, strips: &[Bounds<ScaledPixels>]) -> Edges<ScaledPixels> {
    let near = |a: ScaledPixels, b: ScaledPixels| (a.0 - b.0).abs() < 0.01;
    let wide = |m: &&Bounds<ScaledPixels>| near(m.size.width, outer.size.width);
    let mut edges = Edges::default();
    for m in strips {
        if wide(&m) && near(m.top(), outer.top()) {
            edges.top = m.size.height;
        } else if wide(&m) && near(m.bottom(), outer.bottom()) {
            edges.bottom = m.size.height;
        } else if near(m.left(), outer.left()) {
            edges.left = m.size.width;
        } else if near(m.right(), outer.right()) {
            edges.right = m.size.width;
        }
    }
    edges
}
