//! Literal, case-insensitive page search. Offsets are Unicode character indexes.
use std::ops::Range;

use eframe::egui::{Galley, Rect, pos2, text::CharIndex};

#[derive(Default)]
pub struct PageFind {
    pub open: bool,
    pub focus: bool,
    pub query: String,
    pub index: usize,
    pub reveal: bool,
    pub page: String,
    pub ranges: Vec<Range<usize>>,
    pub selection: Option<Range<usize>>,
}

impl PageFind {
    pub fn refresh(&mut self, text: &str) {
        self.ranges = matches(text, &self.query);
        self.index = self.index.min(self.ranges.len().saturating_sub(1));
    }
}

pub fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    let mut needle = query.chars();
    let Some(first) = needle.next() else {
        return Vec::new();
    };
    let same = |a: char, b: char| {
        if a.is_ascii() && b.is_ascii() {
            a.eq_ignore_ascii_case(&b)
        } else {
            a.to_lowercase().eq(b.to_lowercase())
        }
    };
    let len = query.chars().count();
    let mut found = Vec::new();
    let mut chars = text.chars().enumerate();
    while let Some((start, ch)) = chars.next() {
        if same(ch, first) {
            let mut rest = chars.clone();
            if needle
                .clone()
                .all(|q| rest.next().is_some_and(|(_, c)| same(c, q)))
            {
                found.push(start..start + len);
                chars = rest;
            }
        }
    }
    found
}

pub fn visible_matches(
    galley: &Galley,
    clip: Rect,
    ranges: &[Range<usize>],
    mut paint: impl FnMut(usize, Rect),
) {
    let mut start = 0;
    for row in &galley.rows {
        if row.min_y() > clip.bottom() || ranges.is_empty() {
            break;
        }
        let end = start + row.char_count_excluding_newline().0;
        if row.max_y() >= clip.top() {
            let first = ranges.partition_point(|r| r.end <= start);
            for (i, range) in ranges[first..].iter().enumerate() {
                if range.start >= end {
                    break;
                }
                if end > start {
                    let left = row.x_offset(CharIndex(range.start.saturating_sub(start)));
                    let right = row.x_offset(CharIndex(range.end.min(end) - start));
                    paint(
                        first + i,
                        Rect::from_min_max(
                            pos2(row.pos.x + left, row.min_y()),
                            pos2(row.pos.x + right, row.max_y()),
                        ),
                    );
                }
            }
        }
        start += row.char_count_including_newline().0;
    }
}

pub fn step(index: usize, count: usize, backwards: bool) -> usize {
    if count == 0 {
        0
    } else if backwards {
        (index + count - 1) % count
    } else {
        (index + 1) % count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_unicode_matches_use_character_offsets() {
        assert_eq!(
            matches("🍎 Café\ncAFÉ + café", "café"),
            vec![2..6, 7..11, 14..18]
        );
        assert_eq!(matches("a.b a+b", "."), vec![1..2]);
        assert!(matches("hello", "").is_empty());
        assert!(matches("hello", "missing").is_empty());
        assert_eq!(matches("aaaa", "aa"), vec![0..2, 2..4]);
    }
    #[test]
    fn navigation_wraps_and_handles_no_matches() {
        assert_eq!(step(2, 3, false), 0);
        assert_eq!(step(0, 3, true), 2);
        assert_eq!(step(0, 0, true), 0);
    }

    #[test]
    fn matching_keeps_unicode_boundaries_even_when_lowercase_expands() {
        assert_eq!(matches("İiİI", "i"), vec![1..2, 3..4]);
        assert_eq!(matches("İiİI", "İ"), vec![0..1, 2..3]);
        assert_eq!(matches("🌊aabAAB", "ab"), vec![2..4, 5..7]);
    }

    #[test]
    fn a_wrapped_match_only_paints_its_visible_rows() {
        use eframe::egui::{self, Color32, FontId};
        let ctx = egui::Context::default();
        ctx.run_ui(Default::default(), |ui| {
            let text = "fiesta\n\nfiesta\nfiesta";
            let ranges = matches(text, "fiesta");
            let galley = ui.fonts_mut(|f| {
                f.layout(text.into(), FontId::monospace(16.0), Color32::WHITE, 32.0)
            });
            let row = &galley.rows[galley.rows.len() - 1];
            assert!(row.glyphs.len() < 6);
            let clip = row.rect().shrink(1.0);
            let mut painted = Vec::new();
            visible_matches(&galley, clip, &ranges, |i, rect| painted.push((i, rect)));
            assert_eq!(painted, vec![(2, row.rect())]);
            let mut all = Vec::new();
            visible_matches(&galley, Rect::EVERYTHING, &ranges, |i, rect| {
                all.push((i, rect))
            });
            assert!(all.len() > ranges.len());
            assert_eq!(all.len(), galley.rows.len() - 1);
            assert!(all.iter().all(|(_, rect)| rect.width() > 0.0));
        })
        .textures_delta
        .clear();
    }
}
