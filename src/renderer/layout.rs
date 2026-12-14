//! Logical layout only; no GPU or Wayland dependencies.
#![allow(dead_code)]
use super::hierarchy::Rect;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitLayout {
    pub sidebar: Rect,
    pub content: Rect,
}
pub fn horizontal_split(
    size: [f32; 2],
    padding: f32,
    gap: f32,
    sidebar: f32,
    min_content: f32,
) -> Option<SplitLayout> {
    if !size
        .into_iter()
        .chain([padding, gap, sidebar, min_content])
        .all(|x| x.is_finite() && x >= 0.0)
    {
        return None;
    }
    let h = size[1] - 2.0 * padding;
    let available = size[0] - 2.0 * padding - gap - sidebar;
    if h <= 0.0 || available < min_content || available <= 0.0 {
        return None;
    }
    Some(SplitLayout {
        sidebar: Rect([padding, padding, sidebar, h]),
        content: Rect([padding + sidebar + gap, padding, available, h]),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sidebar_fixed_content_resizes() {
        let a = horizontal_split([800.0, 500.0], 16.0, 12.0, 200.0, 240.0).unwrap();
        let b = horizontal_split([1000.0, 600.0], 16.0, 12.0, 200.0, 240.0).unwrap();
        assert_eq!(a.sidebar.0[2], b.sidebar.0[2]);
        assert_eq!(b.content.0[2] - a.content.0[2], 200.0);
        assert!(horizontal_split([400.0, 500.0], 16.0, 12.0, 200.0, 240.0).is_none());
    }
}

#[cfg(feature = "lab")]
/// Fixed-height rows in a logical content rectangle, independent of raster scale.
pub fn vertical_rows(
    bounds: Rect,
    padding: f32,
    row_height: f32,
    gap: f32,
    count: usize,
) -> Vec<Rect> {
    if !bounds.valid()
        || ![padding, row_height, gap]
            .into_iter()
            .all(|v| v.is_finite() && v >= 0.0)
        || row_height == 0.0
    {
        return Vec::new();
    }
    let [x, y, w, h] = bounds.0;
    let inner = Rect([
        x + padding,
        y + padding,
        w - 2.0 * padding,
        h - 2.0 * padding,
    ]);
    if !inner.valid() {
        return Vec::new();
    }
    (0..count)
        .map_while(|i| {
            Rect([
                inner.0[0],
                inner.0[1] + i as f32 * (row_height + gap),
                inner.0[2],
                row_height,
            ])
            .intersect(inner)
        })
        .collect()
}
#[cfg(all(test, feature = "lab"))]
mod row_tests {
    use super::*;
    #[test]
    fn rows_clip_to_available_height() {
        let r = vertical_rows(Rect([0.0, 0.0, 200.0, 100.0]), 10.0, 30.0, 5.0, 10);
        assert_eq!(r.len(), 3);
        assert_eq!(r[2].0, [10.0, 80.0, 180.0, 10.0]);
    }
}
