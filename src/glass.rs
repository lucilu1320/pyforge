//! Liquid Glass, rendered for real.
//!
//! egui has no backdrop filter, so this module supplies one. Each glass shape
//! is a paint callback that, at the moment it is drawn:
//!
//!   1. copies the pixels already on screen beneath it,
//!   2. downsamples and Gaussian-blurs them off-screen,
//!   3. composites the result back through a rounded-rect signed-distance
//!      field with edge refraction, a luminosity tint, a specular rim and a
//!      soft drop shadow.
//!
//! Because the capture happens in paint order, whatever is underneath (code
//! scrolling by, a caret blinking) shows through live. If the GPU cannot do
//! this, or the user asks for reduced transparency, the same shapes fall back
//! to opaque surfaces with identical geometry.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke};

/// Space around a shape that the callback also covers: room for the shadow
/// and for refraction to pull in pixels from just outside the edge.
pub const MARGIN: f32 = 26.0;

const VERT: &str = r#"
#if NEW_SHADER_INTERFACE
  in vec2 a_pos;
#else
  attribute vec2 a_pos;
#endif
void main() { gl_Position = vec4(a_pos, 0.0, 1.0); }
"#;

const FRAG_HEAD: &str = r#"
#ifdef GL_ES
  #ifdef GL_FRAGMENT_PRECISION_HIGH
    precision highp float;
  #else
    precision mediump float;
  #endif
#endif
#if NEW_SHADER_INTERFACE
  out vec4 f_color;
  #define gl_FragColor f_color
  #define texture2D texture
#endif
"#;

const FRAG_DOWN: &str = r#"
uniform sampler2D u_tex;
uniform vec2 u_alloc;
uniform vec2 u_size;
uniform float u_ds;
vec3 tap(vec2 px) {
    px = clamp(px, vec2(0.5), u_size - vec2(0.5));
    return texture2D(u_tex, px / u_alloc).rgb;
}
void main() {
    vec2 c = gl_FragCoord.xy * u_ds;
    float o = u_ds * 0.25;
    vec3 s = tap(c + vec2(-o, -o)) + tap(c + vec2(o, -o)) + tap(c + vec2(-o, o)) + tap(c + vec2(o, o));
    gl_FragColor = vec4(s * 0.25, 1.0);
}
"#;

const FRAG_BLUR: &str = r#"
uniform sampler2D u_tex;
uniform vec2 u_alloc;
uniform vec2 u_size;
uniform vec2 u_dir;
vec3 tap(vec2 px) {
    px = clamp(px, vec2(0.5), u_size - vec2(0.5));
    return texture2D(u_tex, px / u_alloc).rgb;
}
void main() {
    vec2 c = gl_FragCoord.xy;
    vec3 s = tap(c) * 0.2270270270;
    s += (tap(c + u_dir * 1.3846153846) + tap(c - u_dir * 1.3846153846)) * 0.3162162162;
    s += (tap(c + u_dir * 3.2307692308) + tap(c - u_dir * 3.2307692308)) * 0.0702702703;
    gl_FragColor = vec4(s, 1.0);
}
"#;

const FRAG_COMP: &str = r#"
uniform sampler2D u_blur;
uniform vec2 u_cap_origin;
uniform vec2 u_cap_size;
uniform vec2 u_blur_alloc;
uniform float u_ds;
uniform vec2 u_center;
uniform vec2 u_half;
uniform float u_radius;
uniform vec4 u_tint;
uniform float u_sat;
uniform float u_rim;
uniform float u_shadow;
uniform float u_refract;
uniform float u_ppp;
uniform float u_opacity;
uniform vec3 u_glow;
uniform float u_mode;
uniform float u_edge;

float sd_box(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}
vec3 backdrop(vec2 px) {
    vec2 local = clamp(px - u_cap_origin, vec2(0.5), u_cap_size - vec2(0.5));
    return texture2D(u_blur, (local / u_ds) / u_blur_alloc).rgb;
}
void main() {
    vec2 frag = gl_FragCoord.xy;
    vec2 p = frag - u_center;

    if (u_mode > 0.5) {
        // Scroll edge: content dissolves as it passes under floating controls.
        float t = clamp((p.y + u_half.y) / (2.0 * u_half.y), 0.0, 1.0);
        float a = t * t * (3.0 - 2.0 * t);
        vec3 c = mix(backdrop(frag), u_tint.rgb, u_tint.a * a);
        a *= u_opacity;
        gl_FragColor = vec4(c * a, a);
        return;
    }

    float d = sd_box(p, u_half, u_radius);
    float inside = clamp(0.5 - d, 0.0, 1.0);

    // Drop shadow, drawn only where the glass is not.
    float dsh = sd_box(p + vec2(0.0, 4.0 * u_ppp), u_half, u_radius);
    float shadow = u_shadow * exp(-max(dsh, 0.0) / (8.0 * u_ppp)) * (1.0 - inside);

    // Surface normal from the distance field.
    vec2 e = vec2(1.0, 0.0);
    vec2 g = vec2(sd_box(p + e.xy, u_half, u_radius) - sd_box(p - e.xy, u_half, u_radius),
                  sd_box(p + e.yx, u_half, u_radius) - sd_box(p - e.yx, u_half, u_radius));
    vec2 n = g / max(length(g), 0.0001);

    // The rim behaves like a lens: it bends in what lies just beyond it.
    float rim_w = max(min(u_radius, 16.0 * u_ppp), 1.0);
    float t = clamp(1.0 + d / rim_w, 0.0, 1.0);
    float lens = t * t * t;
    vec2 bend = n * lens * u_refract;
    vec3 c = backdrop(frag + bend);
    // A touch of dispersion right at the edge.
    c.r = mix(c.r, backdrop(frag + bend * 1.35).r, 0.6 * lens);
    c.b = mix(c.b, backdrop(frag + bend * 0.65).b, 0.6 * lens);

    float lum = dot(c, vec3(0.2126, 0.7152, 0.0722));
    c = mix(vec3(lum), c, u_sat);
    c = mix(c, u_tint.rgb, u_tint.a);

    // Specular highlight: key light from the upper left, a fainter return
    // along the opposite edge.
    vec2 light = normalize(vec2(-0.5, 0.86));
    float facing = dot(n, light);
    float band = smoothstep(-1.7 * u_ppp, -0.15 * u_ppp, d);
    float spec = band * (0.22 + 0.78 * pow(abs(facing), 1.6)) * mix(0.42, 1.0, step(0.0, facing));
    c += u_rim * spec;
    c += u_rim * 0.16 * lens * max(facing, 0.0);

    // On light backdrops a white rim vanishes, so a faint dark hairline
    // carries the silhouette instead.
    c = mix(c, vec3(0.0), u_edge * smoothstep(-1.4 * u_ppp, -0.2 * u_ppp, d));

    // Pointer proximity energises the surface.
    vec2 gp = frag - u_glow.xy;
    float glow = u_glow.z * exp(-dot(gp, gp) / (2.0 * 70.0 * 70.0 * u_ppp * u_ppp));
    c += glow * 0.09;

    float a = inside * u_opacity;
    gl_FragColor = vec4(c * a, a) + vec4(0.0, 0.0, 0.0, shadow * u_opacity) * (1.0 - a);
}
"#;

struct Target {
    tex: glow::Texture,
    fbo: Option<glow::Framebuffer>,
    w: i32,
    h: i32,
}

pub struct GlassGl {
    vbo: glow::Buffer,
    vao: Option<glow::VertexArray>,
    down: glow::Program,
    blur: glow::Program,
    comp: glow::Program,
    cap: Target,
    a: Target,
    b: Target,
}

#[derive(Clone, Copy)]
pub struct Params {
    pub rect: Rect,
    pub radius: f32,
    pub tint: [f32; 4],
    pub sat: f32,
    pub rim: f32,
    pub shadow: f32,
    pub refract: f32,
    pub blur: f32,
    pub opacity: f32,
    pub glow: f32,
    pub pointer: Pos2,
    /// Strength of the dark perimeter hairline (light appearance).
    pub outline: f32,
    pub edge: bool,
}

unsafe fn compile(
    gl: &glow::Context,
    ver: egui_glow::ShaderVersion,
    frag: &str,
) -> Result<glow::Program, String> {
    unsafe {
        let head = format!(
            "{}#define NEW_SHADER_INTERFACE {}\n",
            ver.version_declaration(),
            ver.is_new_shader_interface() as i32
        );
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, src) in [
            (glow::VERTEX_SHADER, format!("{head}{VERT}")),
            (glow::FRAGMENT_SHADER, format!("{head}{FRAG_HEAD}{frag}")),
        ] {
            let sh = gl.create_shader(kind)?;
            gl.shader_source(sh, &src);
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                return Err(gl.get_shader_info_log(sh));
            }
            gl.attach_shader(program, sh);
            shaders.push(sh);
        }
        gl.bind_attrib_location(program, 0, "a_pos");
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(gl.get_program_info_log(program));
        }
        for sh in shaders {
            gl.detach_shader(program, sh);
            gl.delete_shader(sh);
        }
        Ok(program)
    }
}

unsafe fn new_target(gl: &glow::Context, with_fbo: bool) -> Result<Target, String> {
    unsafe {
        let tex = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        for (k, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
        }
        let fbo = if with_fbo {
            Some(gl.create_framebuffer()?)
        } else {
            None
        };
        Ok(Target {
            tex,
            fbo,
            w: 0,
            h: 0,
        })
    }
}

/// Grow-only storage: panels of different sizes share the same textures.
unsafe fn ensure(gl: &glow::Context, t: &mut Target, w: i32, h: i32) -> bool {
    unsafe {
        if t.w >= w && t.h >= h {
            return true;
        }
        let nw = ((w.max(t.w) + 63) / 64) * 64;
        let nh = ((h.max(t.h) + 63) / 64) * 64;
        gl.bind_texture(glow::TEXTURE_2D, Some(t.tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA as i32,
            nw,
            nh,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        t.w = nw;
        t.h = nh;
        if let Some(fbo) = t.fbo {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(t.tex),
                0,
            );
            if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                return false;
            }
        }
        true
    }
}

impl GlassGl {
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let ver = egui_glow::ShaderVersion::get(gl);
            let down = compile(gl, ver, FRAG_DOWN)?;
            let blur = compile(gl, ver, FRAG_BLUR)?;
            let comp = compile(gl, ver, FRAG_COMP)?;

            let vbo = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let quad: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
            let bytes = std::slice::from_raw_parts(quad.as_ptr() as *const u8, 32);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);

            // Core profiles require a vertex array object; legacy ones lack it.
            let vao = if ver.is_new_shader_interface() {
                let vao = gl.create_vertex_array()?;
                gl.bind_vertex_array(Some(vao));
                gl.enable_vertex_attrib_array(0);
                gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
                gl.bind_vertex_array(None);
                Some(vao)
            } else {
                None
            };

            let cap = new_target(gl, false)?;
            let a = new_target(gl, true)?;
            let b = new_target(gl, true)?;
            if gl.get_error() != glow::NO_ERROR {
                return Err("GL error while preparing glass".into());
            }
            Ok(Self {
                vbo,
                vao,
                down,
                blur,
                comp,
                cap,
                a,
                b,
            })
        }
    }

    unsafe fn bind_quad(&self, gl: &glow::Context) {
        unsafe {
            match self.vao {
                Some(vao) => gl.bind_vertex_array(Some(vao)),
                None => {
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
                    gl.enable_vertex_attrib_array(0);
                    gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
                }
            }
        }
    }

    /// Returns false if the pipeline broke, so the caller can stop using it.
    unsafe fn paint(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        fbo: Option<glow::Framebuffer>,
        p: &Params,
    ) -> bool {
        unsafe {
            let ppp = info.pixels_per_point;
            let [sw, sh] = info.screen_size_px;
            let (sw, sh) = (sw as i32, sh as i32);
            let vp = info.viewport_in_pixels();

            let x0 = vp.left_px.max(0);
            let y0 = vp.from_bottom_px.max(0);
            let x1 = (vp.left_px + vp.width_px).min(sw);
            let y1 = (vp.from_bottom_px + vp.height_px).min(sh);
            let (cw, ch) = (x1 - x0, y1 - y0);
            if cw < 2 || ch < 2 {
                return true;
            }

            let mut scissor = [0i32; 4];
            gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor);

            gl.active_texture(glow::TEXTURE0);
            if !ensure(gl, &mut self.cap, cw, ch) {
                return false;
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, fbo);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.cap.tex));
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, x0, y0, cw, ch);

            // Blur at reduced resolution; the kernel spread makes up the radius.
            let ds: i32 = if ppp > 1.5 { 8 } else { 4 };
            let (dw, dh) = ((cw + ds - 1) / ds, (ch + ds - 1) / ds);
            if !ensure(gl, &mut self.a, dw, dh) || !ensure(gl, &mut self.b, dw, dh) {
                gl.bind_framebuffer(glow::FRAMEBUFFER, fbo);
                return false;
            }
            let sigma_texels = (p.blur * ppp / ds as f32).max(0.5);
            let iters = if sigma_texels > 3.4 { 3 } else { 2 };
            let spread = (sigma_texels / (2.0 * (iters as f32).sqrt())).clamp(0.6, 2.4);

            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            self.bind_quad(gl);

            // 1. downsample
            gl.bind_framebuffer(glow::FRAMEBUFFER, self.a.fbo);
            gl.viewport(0, 0, dw, dh);
            gl.use_program(Some(self.down));
            gl.bind_texture(glow::TEXTURE_2D, Some(self.cap.tex));
            let u = |prog, name: &str| gl.get_uniform_location(prog, name);
            gl.uniform_1_i32(u(self.down, "u_tex").as_ref(), 0);
            gl.uniform_2_f32(
                u(self.down, "u_alloc").as_ref(),
                self.cap.w as f32,
                self.cap.h as f32,
            );
            gl.uniform_2_f32(u(self.down, "u_size").as_ref(), cw as f32, ch as f32);
            gl.uniform_1_f32(u(self.down, "u_ds").as_ref(), ds as f32);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);

            // 2. separable Gaussian, ping-ponging between the two targets
            gl.use_program(Some(self.blur));
            gl.uniform_1_i32(u(self.blur, "u_tex").as_ref(), 0);
            gl.uniform_2_f32(
                u(self.blur, "u_alloc").as_ref(),
                self.a.w as f32,
                self.a.h as f32,
            );
            gl.uniform_2_f32(u(self.blur, "u_size").as_ref(), dw as f32, dh as f32);
            let dir = u(self.blur, "u_dir");
            for _ in 0..iters {
                gl.bind_framebuffer(glow::FRAMEBUFFER, self.b.fbo);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.a.tex));
                gl.uniform_2_f32(dir.as_ref(), spread, 0.0);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);

                gl.bind_framebuffer(glow::FRAMEBUFFER, self.a.fbo);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.b.tex));
                gl.uniform_2_f32(dir.as_ref(), 0.0, spread);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }

            // 3. composite onto the screen
            gl.bind_framebuffer(glow::FRAMEBUFFER, fbo);
            gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(scissor[0], scissor[1], scissor[2], scissor[3]);
            gl.enable(glow::BLEND);
            gl.use_program(Some(self.comp));
            gl.bind_texture(glow::TEXTURE_2D, Some(self.a.tex));

            let r = p.rect;
            let cx = (r.min.x + r.max.x) * 0.5 * ppp;
            let cy = sh as f32 - (r.min.y + r.max.y) * 0.5 * ppp;
            let c = self.comp;
            gl.uniform_1_i32(u(c, "u_blur").as_ref(), 0);
            gl.uniform_2_f32(u(c, "u_cap_origin").as_ref(), x0 as f32, y0 as f32);
            gl.uniform_2_f32(u(c, "u_cap_size").as_ref(), cw as f32, ch as f32);
            gl.uniform_2_f32(
                u(c, "u_blur_alloc").as_ref(),
                self.a.w as f32,
                self.a.h as f32,
            );
            gl.uniform_1_f32(u(c, "u_ds").as_ref(), ds as f32);
            gl.uniform_2_f32(u(c, "u_center").as_ref(), cx, cy);
            gl.uniform_2_f32(
                u(c, "u_half").as_ref(),
                r.width() * 0.5 * ppp,
                r.height() * 0.5 * ppp,
            );
            gl.uniform_1_f32(u(c, "u_radius").as_ref(), p.radius * ppp);
            gl.uniform_4_f32(
                u(c, "u_tint").as_ref(),
                p.tint[0],
                p.tint[1],
                p.tint[2],
                p.tint[3],
            );
            gl.uniform_1_f32(u(c, "u_sat").as_ref(), p.sat);
            gl.uniform_1_f32(u(c, "u_rim").as_ref(), p.rim);
            gl.uniform_1_f32(u(c, "u_shadow").as_ref(), p.shadow);
            gl.uniform_1_f32(u(c, "u_refract").as_ref(), p.refract * ppp);
            gl.uniform_1_f32(u(c, "u_ppp").as_ref(), ppp);
            gl.uniform_1_f32(u(c, "u_opacity").as_ref(), p.opacity);
            gl.uniform_3_f32(
                u(c, "u_glow").as_ref(),
                p.pointer.x * ppp,
                sh as f32 - p.pointer.y * ppp,
                p.glow,
            );
            gl.uniform_1_f32(u(c, "u_mode").as_ref(), if p.edge { 1.0 } else { 0.0 });
            gl.uniform_1_f32(u(c, "u_edge").as_ref(), p.outline);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);

            if self.vao.is_some() {
                gl.bind_vertex_array(None);
            }
            gl.get_error() == glow::NO_ERROR
        }
    }
}

/// Handle shared between the UI thread and the paint callbacks.
#[derive(Clone)]
pub struct Glass {
    gl: Option<Arc<Mutex<GlassGl>>>,
    healthy: Arc<AtomicBool>,
}

impl Glass {
    pub fn new(gl: Option<&Arc<glow::Context>>) -> Self {
        let inner = gl.and_then(|gl| match GlassGl::new(gl) {
            Ok(g) => Some(g),
            Err(e) => {
                // Not fatal: every glass surface has an opaque stand-in.
                eprintln!(
                    "pyforge: glass renderer unavailable, using opaque surfaces ({})",
                    e.trim()
                );
                None
            }
        });
        let healthy = Arc::new(AtomicBool::new(inner.is_some()));
        Self {
            gl: inner.map(|g| Arc::new(Mutex::new(g))),
            healthy,
        }
    }

    pub fn available(&self) -> bool {
        self.gl.is_some() && self.healthy.load(Ordering::Relaxed)
    }

    pub fn draw(&self, painter: &Painter, p: Params) {
        let Some(gl) = self.gl.clone() else { return };
        let healthy = self.healthy.clone();
        let rect = if p.edge {
            p.rect
        } else {
            p.rect.expand(MARGIN)
        };
        let cb = egui_glow::CallbackFn::new(move |info, painter| {
            if !healthy.load(Ordering::Relaxed) {
                return;
            }
            if let Ok(mut g) = gl.lock() {
                let ok = unsafe { g.paint(painter.gl(), &info, painter.intermediate_fbo(), &p) };
                if !ok && healthy.swap(false, Ordering::Relaxed) {
                    eprintln!(
                        "pyforge: glass renderer hit a GL error, switching to opaque surfaces"
                    );
                }
            }
        });
        painter.add(egui::PaintCallback {
            rect,
            callback: Arc::new(cb),
        });
    }
}

/// Opaque stand-in with the same silhouette, for reduced transparency or
/// hardware without the needed GL features.
pub fn solid(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
    edge: Color32,
    shadow: f32,
) {
    if shadow > 0.0 {
        let sh = egui::epaint::Shadow {
            offset: [0, 4],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha((shadow * 255.0) as u8),
        };
        painter.add(sh.as_shape(rect, CornerRadius::from(radius)));
    }
    painter.rect(
        rect,
        radius,
        fill,
        Stroke::new(1.0_f32, edge),
        egui::StrokeKind::Inside,
    );
}
