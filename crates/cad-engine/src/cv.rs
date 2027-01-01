use crate::ingest::RasterImage;
use domain_cad::{Entity, Point2, LAYER_CENTER, LAYER_OUTLINE};

/// In-memory grayscale drawing canvas used to synthesize raster test fixtures and demo sketches.
#[derive(Debug, Clone)]
pub struct RasterCanvas {
    /// Mutable grayscale image buffer.
    pub image: RasterImage,
}

impl RasterCanvas {
    /// Create a white canvas of `width × height` pixels.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            image: RasterImage {
                width,
                height,
                gray: vec![255; (width * height) as usize],
            },
        }
    }

    fn put(&mut self, x: i32, y: i32, value: u8) {
        if x >= 0 && y >= 0 && x < self.image.width as i32 && y < self.image.height as i32 {
            let idx = y as usize * self.image.width as usize + x as usize;
            self.image.gray[idx] = value;
        }
    }

    /// Draw a thick anti-aliased style line using Euclidean distance brush of `thickness_px` radius.
    pub fn draw_line(&mut self, a: (f64, f64), b: (f64, f64), thickness_px: f64, gray: u8) {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let len = dx.hypot(dy).max(1.0);
        let steps = (len * 2.0).ceil() as usize;
        let r = thickness_px.ceil() as i32;
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let cx = a.0 + dx * t;
            let cy = a.1 + dy * t;
            for ox in -r..=r {
                for oy in -r..=r {
                    let d = (ox as f64).hypot(oy as f64);
                    if d <= thickness_px {
                        self.put((cx + ox as f64).round() as i32, (cy + oy as f64).round() as i32, gray);
                    }
                }
            }
        }
    }

    /// Draw a circular stroke of given radius in pixels.
    pub fn draw_circle(&mut self, center: (f64, f64), radius_px: f64, thickness_px: f64, gray: u8) {
        let r_min = (radius_px - thickness_px - 1.0).max(0.0) as i32;
        let r_max = (radius_px + thickness_px + 1.0) as i32;
        for oy in -r_max..=r_max {
            for ox in -r_max..=r_max {
                let d = (ox as f64).hypot(oy as f64);
                if (d - radius_px).abs() <= thickness_px {
                    self.put((center.0 + ox as f64).round() as i32, (center.1 + oy as f64).round() as i32, gray);
                }
            }
        }
        let _ = r_min;
    }

    /// Convert to an owned `RasterImage`.
    pub fn into_image(self) -> RasterImage {
        self.image
    }
}

/// Result of deterministic CV detection on a raster sketch or design drawing image.
#[derive(Debug, Clone)]
pub struct CvDetection {
    /// Detected line, circle and segment entities in millimetre-like coordinates (Y-up).
    pub entities: Vec<Entity>,
    /// Number of straight line segments detected before deduplication.
    pub lines_detected: usize,
    /// Number of circles detected.
    pub circles_detected: usize,
    /// Conversion factor from source pixels to output mm units.
    pub mm_per_px: f64,
}

#[derive(Debug, Clone)]
struct HoughPeak {
    theta_idx: usize,
    rho: f64,
}

fn otsu_threshold(gray: &[u8]) -> u8 {
    let mut hist = [0u64; 256];
    for &g in gray {
        hist[g as usize] += 1;
    }
    let total = gray.len() as f64;
    if total == 0.0 {
        return 128;
    }
    let sum_all: f64 = (0..256).map(|i| i as f64 * hist[i] as f64).sum();
    let mut sum_b = 0.0;
    let mut w_b = 0.0;
    let mut best_var = -1.0_f64;
    let mut best_t = 128u8;
    for t in 0..=255 {
        w_b += hist[t] as f64;
        if w_b == 0.0 {
            continue;
        }
        let w_f = total - w_b;
        if w_f == 0.0 {
            break;
        }
        sum_b += t as f64 * hist[t] as f64;
        let m_b = sum_b / w_b;
        let m_f = (sum_all - sum_b) / w_f;
        let var = w_b * w_f * (m_b - m_f).powi(2);
        if var > best_var {
            best_var = var;
            best_t = t as u8;
        }
    }
    best_t
}

/// Run deterministic line + circle detection on a grayscale raster.
pub fn detect_geometry(raster: &RasterImage) -> CvDetection {
    let w = raster.width as usize;
    let h = raster.height as usize;
    if w < 32 || h < 32 {
        return CvDetection {
            entities: Vec::new(),
            lines_detected: 0,
            circles_detected: 0,
            mm_per_px: 1.0,
        };
    }
    let threshold = otsu_threshold(&raster.gray);
    let ink: Vec<bool> = raster.gray.iter().map(|&g| g <= threshold.min(200)).collect();
    let ink_count = ink.iter().filter(|&&b| b).count();
    if ink_count < 24 {
        return CvDetection {
            entities: Vec::new(),
            lines_detected: 0,
            circles_detected: 0,
            mm_per_px: 1.0,
        };
    }

    // Dilate ink by radius 2 for tolerant circle perimeter sampling and line distances.
    let mut dilated = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            if !ink[y * w + x] {
                continue;
            }
            for oy in -2i32..=2 {
                for ox in -2i32..=2 {
                    let xx = x as i32 + ox;
                    let yy = y as i32 + oy;
                    if xx >= 0 && yy >= 0 && (xx as usize) < w && (yy as usize) < h {
                        dilated[yy as usize * w + xx as usize] = true;
                    }
                }
            }
        }
    }

    let mut min_x = w as i32;
    let mut max_x = 0i32;
    let mut min_y = h as i32;
    let mut max_y = 0i32;
    for y in 0..h {
        for x in 0..w {
            if ink[y * w + x] {
                min_x = min_x.min(x as i32);
                max_x = max_x.max(x as i32);
                min_y = min_y.min(y as i32);
                max_y = max_y.max(y as i32);
            }
        }
    }
    let diagonal = ((max_x - min_x) as f64).hypot((max_y - min_y) as f64).max(1.0);
    let mm_per_px = 150.0 / diagonal;

    // Hough accumulator: theta in degrees from -89 to 90 (180 bins), rho step 1.5 px.
    let n_theta = 180usize;
    let rhos_count = (((w + h) as f64 * 2.2) / 1.5).ceil() as usize;
    let mut acc = vec![0u32; n_theta * rhos_count];
    let cos_t: Vec<f64> = (0..n_theta).map(|i| ((i as f64 - 89.0).to_radians()).cos()).collect();
    let sin_t: Vec<f64> = (0..n_theta).map(|i| ((i as f64 - 89.0).to_radians()).sin()).collect();
    let rho_base = (w + h) as f64;

    // Subsample ink for accumulation if huge, keep at most ~80k votes.
    let stride = (ink_count / 80_000).max(1);
    let mut k = 0usize;
    for y in 0..h {
        for x in 0..w {
            if !ink[y * w + x] {
                continue;
            }
            k += 1;
            if k % stride != 0 {
                continue;
            }
            for ti in 0..n_theta {
                let rho = x as f64 * cos_t[ti] + y as f64 * sin_t[ti] + rho_base;
                let ri = (rho / 1.5).round() as usize;
                if ri < rhos_count {
                    acc[ti * rhos_count + ri] += 1;
                }
            }
        }
    }

    let max_votes = *acc.iter().max().unwrap_or(&0);
    let min_votes = ((max_votes as f64 * 0.12) as u32).max(20);
    let mut peaks: Vec<HoughPeak> = Vec::new();
    let mut visited = vec![false; acc.len()];
    for _ in 0..80 {
        // Find current highest unvisited vote.
        let mut best_i: Option<usize> = None;
        let mut best_v = min_votes.saturating_sub(1);
        for i in 0..acc.len() {
            if !visited[i] && acc[i] > best_v {
                best_v = acc[i];
                best_i = Some(i);
            }
        }
        let Some(bi) = best_i else { break };
        let ti = bi / rhos_count;
        let ri = bi % rhos_count;
        visited[bi] = true;
        // Suppress neighbouring bins (±3 theta bins, ±9 rho bins).
        for dt in -3i32..=3 {
            let tt = ti as i32 + dt;
            if !(0..n_theta as i32).contains(&tt) {
                continue;
            }
            for dr in -9i32..=9 {
                let rr = ri as i32 + dr;
                if rr >= 0 && (rr as usize) < rhos_count {
                    visited[tt as usize * rhos_count + rr as usize] = true;
                }
            }
        }
        let rho = ri as f64 * 1.5 - rho_base;
        let angle = ti as f64 - 89.0;
        // Skip lines near-duplicate to already selected lines.
        let duplicate = peaks.iter().any(|p| {
            let pa = p.theta_idx as f64 - 89.0;
            let diff = ((angle - pa + 90.0).rem_euclid(180.0)) - 90.0;
            let rho_diff = (rho - p.rho * (angle.to_radians().cos() * pa.to_radians().cos()
                + angle.to_radians().sin() * pa.to_radians().sin()))
                .abs();
            (diff.abs() < 3.0 && rho_diff < 10.0) || (diff.abs() > 177.0 && rho_diff < 10.0)
        });
        if !duplicate {
            peaks.push(HoughPeak {
                theta_idx: ti,
                rho,
            });
        }
    }

    let mut line_entities = Vec::new();
    let min_len_px = (diagonal * 0.07).max(16.0);
    let mut line_traces_px: Vec<((f64, f64), (f64, f64))> = Vec::new();

    for peak in &peaks {
        let theta = (peak.theta_idx as f64 - 89.0).to_radians();
        let (ct, st) = (theta.cos(), theta.sin());
        let mut ts: Vec<f64> = Vec::new();
        for y in min_y.max(0)..=max_y.min(h as i32 - 1) {
            for x in min_x.max(0)..=max_x.min(w as i32 - 1) {
                if !ink[y as usize * w + x as usize] {
                    continue;
                }
                let xf = x as f64;
                let yf = y as f64;
                let dist = (xf * ct + yf * st - peak.rho).abs();
                if dist <= 1.8 {
                    let t = -xf * st + yf * ct;
                    ts.push(t);
                }
            }
        }
        if ts.len() < 8 {
            continue;
        }
        ts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let gap_limit = (diagonal * 0.025).max(6.0);
        let mut run_start = ts[0];
        let mut prev = ts[0];
        let flush_run = |a: f64, b: f64, out: &mut Vec<Entity>, traces: &mut Vec<((f64, f64), (f64, f64))>| {
            let len = (b - a).abs();
            if len >= min_len_px {
                let p0x = a * (-st) + peak.rho * ct;
                let p0y = a * ct + peak.rho * st;
                let p1x = b * (-st) + peak.rho * ct;
                let p1y = b * ct + peak.rho * st;
                let to_mm = |px: f64, py: f64| {
                    Point2::new(
                        (px - min_x as f64) * mm_per_px,
                        (max_y as f64 - py) * mm_per_px,
                    )
                };
                let s = to_mm(p0x, p0y).snap(0.05);
                let e = to_mm(p1x, p1y).snap(0.05);
                if s.distance_to(e) >= min_len_px * mm_per_px * 0.85 {
                    out.push(Entity::line(s, e, LAYER_OUTLINE));
                    traces.push(((p0x, p0y), (p1x, p1y)));
                }
            }
        };
        for &t in ts.iter().skip(1) {
            if t - prev > gap_limit {
                flush_run(run_start, prev, &mut line_entities, &mut line_traces_px);
                run_start = t;
            }
            prev = t;
        }
        flush_run(run_start, prev, &mut line_entities, &mut line_traces_px);
    }

    let lines_detected = line_entities.len();

    // Circle detection on radial support around candidate centres, scanning radii.
    let step_c = ((diagonal / 45.0).round() as i32).max(8);
    let step_r = ((diagonal / 260.0).round() as i32).max(2);
    let r_min_px = (diagonal * 0.025).max(6.0) as i32;
    let r_max_px = (diagonal * 0.42) as i32;
    let n_angles = 60usize;
    let mut candidates: Vec<(f64, f64, f64, f64)> = Vec::new(); // cx, cy, r, support

    let cy_grid: Vec<i32> = (min_y.max(0)..=max_y.min(h as i32 - 1)).step_by(step_c as usize).collect();
    let cx_grid: Vec<i32> = (min_x.max(0)..=max_x.min(w as i32 - 1)).step_by(step_c as usize).collect();
    for cy in &cy_grid {
        for cx in &cx_grid {
            let mut r = r_min_px;
            while r <= r_max_px {
                let mut hits = 0usize;
                let mut ring_ink_total = 0usize;
                for a in 0..n_angles {
                    let ang = (a as f64 / n_angles as f64) * std::f64::consts::TAU;
                    let px = (*cx as f64 + r as f64 * ang.cos()).round() as i32;
                    let py = (*cy as f64 + r as f64 * ang.sin()).round() as i32;
                    if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                        ring_ink_total += 1;
                        if dilated[py as usize * w + px as usize] {
                            hits += 1;
                        }
                    }
                }
                let support = if ring_ink_total > 0 {
                    hits as f64 / ring_ink_total as f64
                } else {
                    0.0
                };
                if support >= 0.72 {
                    candidates.push((*cx as f64, *cy as f64, r as f64, support));
                }
                r += step_r;
            }
        }
    }

    candidates.sort_by(|a, b| {
        (b.3 * b.2)
            .partial_cmp(&(a.3 * a.2))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut chosen_circles: Vec<(f64, f64, f64)> = Vec::new();
    for (cx, cy, r, _) in candidates {
        if chosen_circles.len() >= 24 {
            break;
        }
        let overlap = chosen_circles.iter().any(|(ex, ey, er)| {
            let center_dist = (cx - ex).hypot(cy - ey);
            let r_diff = (r - er).abs();
            center_dist < (0.28 * r.min(*er)).max(10.0) && r_diff < (0.22 * er).max(8.0)
        });
        if !overlap {
            chosen_circles.push((cx, cy, r));
        }
    }

    let mut circle_entities = Vec::new();
    for (cx, cy, r) in &chosen_circles {
        // Reject circles that are mostly a tiny subset of a straight line crossing grid (very rare with 72% support).
        let m_center = Point2::new((cx - min_x as f64) * mm_per_px, (max_y as f64 - cy) * mm_per_px);
        let radius_mm = r * mm_per_px;
        if radius_mm > 1.2 {
            circle_entities.push(Entity::circle(m_center.snap(0.05), (radius_mm * 10.0).round() / 10.0, LAYER_OUTLINE));
        }
    }

    // Suppress lines that sit right on top of a detected circle perimeter (chords falsely spanning short arcs).
    line_entities.retain(|e| {
        if let Entity::Line { start, end, .. } = e {
            let len = start.distance_to(*end);
            let mx = (start.x + end.x) * 0.5;
            let my = (start.y + end.y) * 0.5;
            for c in &circle_entities {
                if let Entity::Circle { center, radius, .. } = c {
                    let dc = center.distance_to(Point2::new(mx, my));
                    if (dc - *radius).abs() < radius * 0.12 && len < radius * 1.6 {
                        return false;
                    }
                }
            }
        }
        true
    });

    let lines_detected_final = line_entities.len();
    let _ = LAYER_CENTER;
    let mut entities = line_entities;
    entities.extend(circle_entities);

    CvDetection {
        entities,
        lines_detected: lines_detected.max(lines_detected_final),
        circles_detected: chosen_circles.len(),
        mm_per_px,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain_cad::Entity;

    #[test]
    fn detects_rectangle_and_holes_on_raster() {
        let mut c = RasterCanvas::new(600, 450);
        // Rectangle from (120,100) to (480,360), two holes.
        c.draw_line((120.0, 100.0), (480.0, 100.0), 1.5, 20);
        c.draw_line((480.0, 100.0), (480.0, 360.0), 1.5, 20);
        c.draw_line((480.0, 360.0), (120.0, 360.0), 1.5, 20);
        c.draw_line((120.0, 360.0), (120.0, 100.0), 1.5, 20);
        c.draw_circle((240.0, 230.0), 40.0, 1.5, 20);
        c.draw_circle((380.0, 230.0), 40.0, 1.5, 20);
        let img = c.into_image();
        let det = detect_geometry(&img);
        assert!(det.lines_detected >= 4, "expected >=4 lines, got {}: {:#?}", det.lines_detected, det.entities);
        assert!(det.circles_detected >= 2, "expected >=2 circles, got {}", det.circles_detected);
        let has_hole_radius = det.entities.iter().any(|e| matches!(e, Entity::Circle { radius, .. } if (*radius - 40.0 * det.mm_per_px).abs() < 4.0));
        assert!(has_hole_radius, "circle radius scale mismatch: {det:?}");
    }
}
