//! TIDE — Built-in 96-frame, 24 fps procedural sequence ("潮汐").
//! Faithfully mirrors `src/player/film.js` entirely in CPU RGBA memory.

use std::f32::consts::TAU;

pub const DEMO_COUNT: usize = 96;
pub const DEMO_FPS: f64 = 24.0;
pub const DEMO_W: usize = 960;
pub const DEMO_H: usize = 540;

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

#[inline]
fn lerp_rgb(c0: [f32; 3], c1: [f32; 3], t: f32) -> [f32; 3] {
    [
        lerp(c0[0], c1[0], t),
        lerp(c0[1], c1[1], t),
        lerp(c0[2], c1[2], t),
    ]
}

#[inline]
fn blend_over(dst: &mut [f32; 3], src: [f32; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    dst[0] = dst[0] * (1.0 - a) + src[0] * a;
    dst[1] = dst[1] * (1.0 - a) + src[1] * a;
    dst[2] = dst[2] * (1.0 - a) + src[2] * a;
}

fn sky_gradient(p: f32) -> [f32; 3] {
    let stops: [(f32, [f32; 3]); 5] = [
        (0.00, [6.0, 21.0, 27.0]),
        (0.32, [10.0, 35.0, 43.0]),
        (0.62, [33.0, 64.0, 63.0]),
        (0.84, [119.0, 72.0, 61.0]),
        (1.00, [217.0, 115.0, 78.0]),
    ];
    for w in stops.windows(2) {
        if p <= w[1].0 {
            let local = (p - w[0].0) / (w[1].0 - w[0].0).max(1e-5);
            return lerp_rgb(w[0].1, w[1].1, local);
        }
    }
    stops[4].1
}

fn sea_gradient(p: f32) -> [f32; 3] {
    let stops: [(f32, [f32; 3]); 5] = [
        (0.00, [23.0, 63.0, 61.0]),
        (0.10, [12.0, 44.0, 45.0]),
        (0.32, [7.0, 31.0, 33.0]),
        (0.66, [4.0, 22.0, 23.0]),
        (1.00, [2.0, 11.0, 12.0]),
    ];
    for w in stops.windows(2) {
        if p <= w[1].0 {
            let local = (p - w[0].0) / (w[1].0 - w[0].0).max(1e-5);
            return lerp_rgb(w[0].1, w[1].1, local);
        }
    }
    stops[4].1
}

pub fn render_tide_frame(frame_idx: usize, w: usize, h: usize) -> egui::ColorImage {
    let wf = w as f32;
    let hf = h as f32;
    let t = (frame_idx % DEMO_COUNT) as f32 / DEMO_COUNT as f32;

    let horizon = hf * 0.615;
    let sun_x = wf * 0.675;
    let sun_y = horizon - hf * 0.048 + (t * TAU).sin() * hf * 0.007;
    let sun_r = hf * 0.077;
    let halo_r = hf * 0.46;

    // Precompute wave heights per column
    struct WaveSpec {
        y: f32,
        amp: f32,
        len: f32,
        cycles: f32,
        phase: f32,
        top: [f32; 3],
        top_a: f32,
        bot: [f32; 3],
        bot_a: f32,
        crest: [f32; 3],
        crest_a: f32,
    }
    let layers = [
        WaveSpec {
            y: 0.665,
            amp: 0.008,
            len: 0.62,
            cycles: 1.0,
            phase: 0.4,
            top: [52.0, 101.0, 94.0],
            top_a: 0.62,
            bot: [10.0, 36.0, 36.0],
            bot_a: 0.88,
            crest: [232.0, 164.0, 120.0],
            crest_a: 0.0,
        },
        WaveSpec {
            y: 0.735,
            amp: 0.014,
            len: 0.53,
            cycles: 2.0,
            phase: 1.9,
            top: [36.0, 79.0, 75.0],
            top_a: 0.66,
            bot: [6.0, 26.0, 27.0],
            bot_a: 0.92,
            crest: [236.0, 171.0, 127.0],
            crest_a: 0.28,
        },
        WaveSpec {
            y: 0.835,
            amp: 0.020,
            len: 0.46,
            cycles: 1.0,
            phase: 3.2,
            top: [24.0, 61.0, 60.0],
            top_a: 0.70,
            bot: [4.0, 18.0, 19.0],
            bot_a: 0.96,
            crest: [239.0, 180.0, 139.0],
            crest_a: 0.24,
        },
        WaveSpec {
            y: 0.955,
            amp: 0.030,
            len: 0.40,
            cycles: 2.0,
            phase: 4.6,
            top: [18.0, 46.0, 46.0],
            top_a: 0.80,
            bot: [2.0, 10.0, 11.0],
            bot_a: 0.99,
            crest: [242.0, 192.0, 151.0],
            crest_a: 0.18,
        },
    ];

    let mut wave_y = vec![[0.0f32; 4]; w];
    for (xi, col) in wave_y.iter_mut().enumerate() {
        let xf = xi as f32;
        for (li, spec) in layers.iter().enumerate() {
            let base_y = hf * spec.y;
            let wl = wf * spec.len;
            let off = t * wl * spec.cycles;
            col[li] = base_y
                + (((xf + off) / wl) * TAU + spec.phase).sin() * hf * spec.amp
                + (((xf * 2.3 - off * 0.7) / wl) * TAU + li as f32 * 1.4).sin()
                    * hf
                    * spec.amp
                    * 0.22;
        }
    }

    let boat_x = wf * 0.225 + (t * TAU).sin() * wf * 0.002;
    let mut pixels = vec![egui::Color32::BLACK; w * h];

    for y in 0..h {
        let yf = y as f32;
        let is_sky = yf < horizon;
        let base_sky_or_sea = if is_sky {
            sky_gradient(yf / horizon.max(1.0))
        } else {
            sea_gradient((yf - horizon) / (hf - horizon).max(1.0))
        };

        // Soft cloud bands in sky
        let mut band_c = [0.0f32; 3];
        let mut band_a = 0.0f32;
        if is_sky {
            for (cy, ch, col, alpha) in [
                (horizon - hf * 0.20, hf * 0.055, [22.0, 48.0, 52.0], 0.55),
                (horizon - hf * 0.135, hf * 0.030, [30.0, 55.0, 55.0], 0.45),
                (horizon - hf * 0.075, hf * 0.018, [62.0, 62.0, 54.0], 0.35),
            ] {
                let d = ((yf - cy).abs()) / (ch * 0.5).max(1.0);
                if d < 1.0 {
                    band_c = col;
                    band_a = (1.0 - d) * alpha;
                }
            }
        }

        let row = &mut pixels[y * w..(y + 1) * w];
        for (x, out_px) in row.iter_mut().enumerate() {
            let xf = x as f32;
            let mut rgb = base_sky_or_sea;

            if is_sky {
                // Halo
                let dist = (xf - sun_x).hypot(yf - sun_y);
                if dist < halo_r {
                    let hr = dist / halo_r;
                    let ha = (1.0 - hr).powf(2.1) * 0.34;
                    blend_over(&mut rgb, [248.0, 165.0, 112.0], ha);
                }
                if band_a > 0.0 {
                    blend_over(&mut rgb, band_c, band_a);
                }
                // Sun disc
                if dist <= sun_r {
                    let sr = (dist / sun_r).clamp(0.0, 1.0);
                    let mut sun_col = lerp_rgb([255.0, 243.0, 220.0], [239.0, 185.0, 136.0], sr);
                    let edge_aa = ((sun_r - dist) * 1.2).clamp(0.0, 1.0);
                    // Cloud slice across sun
                    let slice_top = sun_y + sun_r * 0.16;
                    let slice_h = sun_r * 0.34;
                    if yf >= slice_top && yf <= slice_top + slice_h {
                        let sp = (yf - slice_top) / slice_h;
                        let sa = (1.0 - (sp - 0.45).abs() * 2.1).clamp(0.0, 1.0) * 0.42;
                        blend_over(&mut sun_col, [31.0, 48.0, 45.0], sa);
                    }
                    blend_over(&mut rgb, sun_col, edge_aa);
                }
                // Sailboat silhouette right above horizon
                let dx_b = xf - boat_x;
                let dy_b = (horizon - 1.0) - yf;
                if dy_b >= 0.0 && dy_b <= hf * 0.042 && dx_b >= 0.0 {
                    let max_w = (1.0 - dy_b / (hf * 0.042)) * (wf * 0.016);
                    if dx_b <= max_w {
                        blend_over(&mut rgb, [6.0, 18.0, 20.0], 0.88);
                    }
                }
            } else {
                // Warm water glow right below horizon
                let warm_h = hf * 0.055;
                if yf < horizon + warm_h {
                    let wp = (yf - horizon) / warm_h;
                    blend_over(&mut rgb, [206.0, 110.0, 78.0], (1.0 - wp) * 0.28);
                }

                // Wave layers
                let wy = wave_y[x];
                for (li, spec) in layers.iter().enumerate() {
                    let top_y = wy[li];
                    if yf >= top_y {
                        let lp = ((yf - top_y) / (hf - top_y).max(1.0)).clamp(0.0, 1.0);
                        let wcol = lerp_rgb(spec.top, spec.bot, (lp / 0.65).clamp(0.0, 1.0));
                        let wa = lerp(spec.top_a, spec.bot_a, lp);
                        blend_over(&mut rgb, wcol, wa);
                    }
                    if spec.crest_a > 0.0 {
                        let cd = (yf - top_y).abs();
                        if cd < 1.4 {
                            blend_over(&mut rgb, spec.crest, (1.0 - cd / 1.4) * spec.crest_a);
                        }
                    }
                }

                // Sun reflection on sea
                let rx = (xf - sun_x) / (sun_r * 2.6);
                let ry = (yf - (horizon + hf * 0.02)) / (sun_r * 2.6 * 3.2);
                let rdist = rx.hypot(ry);
                if rdist < 1.0 {
                    let ra = (1.0 - rdist).powf(1.9) * 0.24;
                    blend_over(&mut rgb, [246.0, 168.0, 114.0], ra);
                }
            }

            // Horizon haze + crisp line
            let hd = (yf - horizon).abs();
            if hd < hf * 0.038 {
                let ha = (1.0 - hd / (hf * 0.038)).powi(2) * 0.14;
                blend_over(&mut rgb, [246.0, 178.0, 128.0], ha);
            }
            if (yf - (horizon - 0.5)).abs() < 0.9 {
                blend_over(&mut rgb, [250.0, 190.0, 140.0], 0.32);
            }

            // Subtle film grain hash
            let hash = ((x as u32).wrapping_mul(374761393))
                ^ ((y as u32).wrapping_mul(668265263))
                ^ ((frame_idx as u32).wrapping_mul(2246822519));
            let noise =
                (((hash ^ (hash >> 13)).wrapping_mul(1274126177) >> 24) as f32 / 255.0 - 0.5) * 7.0;

            *out_px = egui::Color32::from_rgb(
                (rgb[0] + noise).clamp(0.0, 255.0) as u8,
                (rgb[1] + noise).clamp(0.0, 255.0) as u8,
                (rgb[2] + noise).clamp(0.0, 255.0) as u8,
            );
        }
    }

    // Moving glints over sea
    for k in 0..48usize {
        let p = k as f32 / 48.0;
        let gy = (horizon + (hf - horizon) * p.powf(1.42)) as usize;
        if gy >= h {
            continue;
        }
        let spread = hf * 0.012 + p * hf * 0.15;
        let gx = sun_x + (k as f32 * 2.47 + t * TAU * 2.0).sin() * spread;
        let gw = (hf * 0.006 + p * hf * 0.05)
            * (0.45 + 0.9 * (k as f32 * 1.71 + t * TAU * 3.0).sin().abs());
        let ga =
            (0.05 + 0.14 * (1.0 - p)) * (0.6 + 0.6 * (k as f32 * 1.1 + t * TAU * 4.0).sin().abs());
        let x0 = ((gx - gw * 0.5).max(0.0) as usize).min(w);
        let x1 = ((gx + gw * 0.5).max(0.0) as usize).min(w);
        for px in &mut pixels[gy * w + x0..gy * w + x1] {
            let mut c = [px.r() as f32, px.g() as f32, px.b() as f32];
            blend_over(&mut c, [248.0, 190.0, 141.0], ga);
            *px = egui::Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8);
        }
    }

    egui::ColorImage::new([w, h], pixels)
}
