use glam::Vec2;

pub fn point_to_segment_dist(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len_sq = ab.dot(ab);
    if len_sq < 1e-12 {
        return (p - a).length();
    }
    let t = (p - a).dot(ab) / len_sq;
    (p - (a + ab * t.clamp(0.0, 1.0))).length()
}

pub fn point_in_polygon(p: Vec2, verts: &[Vec2]) -> bool {
    let mut inside = false;
    let mut j = verts.len() - 1;
    for i in 0..verts.len() {
        let vi = verts[i];
        let vj = verts[j];
        if ((vi.y > p.y) != (vj.y > p.y))
            && (p.x < (vj.x - vi.x) * (p.y - vi.y) / (vj.y - vi.y) + vi.x)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn point_in_rect(p: Vec2, lo: Vec2, hi: Vec2) -> bool {
    p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y
}

/// The polygon and the axis-aligned rect `lo..=hi` share any area.
pub fn polygon_overlaps_rect(verts: &[Vec2], lo: Vec2, hi: Vec2) -> bool {
    let corners = [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)];
    verts.iter().any(|&v| point_in_rect(v, lo, hi))
        || (0..corners.len())
            .any(|i| line_intersects_polygon(corners[i], corners[(i + 1) % corners.len()], verts))
}

pub fn segments_intersect(a1: Vec2, a2: Vec2, b1: Vec2, b2: Vec2) -> bool {
    let d1 = a2 - a1;
    let d2 = b2 - b1;
    let cross = d1.x * d2.y - d1.y * d2.x;
    if cross.abs() < 1e-10 {
        return false;
    }
    let d = b1 - a1;
    let t = (d.x * d2.y - d.y * d2.x) / cross;
    let u = (d.x * d1.y - d.y * d1.x) / cross;
    (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)
}

pub fn line_intersects_polygon(a: Vec2, b: Vec2, verts: &[Vec2]) -> bool {
    if point_in_polygon(a, verts) || point_in_polygon(b, verts) {
        return true;
    }
    let n = verts.len();
    for i in 0..n {
        if segments_intersect(a, b, verts[i], verts[(i + 1) % n]) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rect_overlaps_a_polygon_it_touches_but_holds_no_vertex_of() {
        let square = [
            Vec2::new(0., 0.),
            Vec2::new(100., 0.),
            Vec2::new(100., 100.),
            Vec2::new(0., 100.),
        ];
        let overlaps = |lo: [f32; 2], hi: [f32; 2]| {
            polygon_overlaps_rect(&square, Vec2::from_array(lo), Vec2::from_array(hi))
        };
        assert!(overlaps([40., 40.], [60., 60.]), "a rect inside the square");
        assert!(overlaps([90., 40.], [110., 60.]), "a rect across one edge");
        assert!(
            overlaps([-10., -10.], [110., 110.]),
            "a rect around the square"
        );
        assert!(!overlaps([200., 200.], [300., 300.]), "a disjoint rect");
    }
}
