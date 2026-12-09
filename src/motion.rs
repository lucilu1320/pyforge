//! Spring-driven animation.
//!
//! Positions and sizes follow a damped spring rather than a fixed-duration
//! ease, so a change of target mid-flight carries its velocity instead of
//! restarting. Opacity uses a critically damped spring (no overshoot).

use egui::{Context, Id};

#[derive(Clone, Copy, Default)]
struct State {
    x: f32,
    v: f32,
    init: bool,
}

#[derive(Clone, Copy)]
pub struct Spring {
    pub stiffness: f32,
    pub damping: f32,
}

/// Quick and settled: opacity, colour, hover.
pub const SNAPPY: Spring = Spring {
    stiffness: 520.0,
    damping: 1.0,
};
/// Layout moves: a hint of overshoot gives the fluid feel.
pub const FLUID: Spring = Spring {
    stiffness: 300.0,
    damping: 0.82,
};

fn reduce_id() -> Id {
    Id::unique("pyforge.reduce_motion")
}

pub fn set_reduced(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(reduce_id(), on));
}

pub fn reduced(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(reduce_id()).unwrap_or(false))
}

pub fn spring(ctx: &Context, id: Id, target: f32, s: Spring) -> f32 {
    if reduced(ctx) {
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                State {
                    x: target,
                    v: 0.0,
                    init: true,
                },
            )
        });
        return target;
    }
    let mut st: State = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    if !st.init {
        st = State {
            x: target,
            v: 0.0,
            init: true,
        };
    }
    let dt = ctx.input(|i| i.stable_dt).min(1.0 / 20.0);
    let k = s.stiffness;
    let c = 2.0 * s.damping * k.sqrt();
    // Sub-step so stiff springs stay stable at low frame rates.
    let steps = 4;
    let h = dt / steps as f32;
    for _ in 0..steps {
        let a = -k * (st.x - target) - c * st.v;
        st.v += a * h;
        st.x += st.v * h;
    }
    let scale = target.abs().max(1.0);
    if (st.x - target).abs() < 0.0015 * scale && st.v.abs() < 0.02 * scale {
        st.x = target;
        st.v = 0.0;
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, st));
    st.x
}

/// 0..1 presence value for things that appear and disappear.
pub fn presence(ctx: &Context, id: Id, shown: bool) -> f32 {
    spring(ctx, id, if shown { 1.0 } else { 0.0 }, SNAPPY).clamp(0.0, 1.0)
}

/// Starts an animation from a given value (e.g. a sheet entering from 0).
pub fn prime(ctx: &Context, id: Id, from: f32) {
    let known = ctx
        .data(|d| d.get_temp::<State>(id))
        .map(|s| s.init)
        .unwrap_or(false);
    if !known {
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                State {
                    x: from,
                    v: 0.0,
                    init: true,
                },
            )
        });
    }
}

pub fn forget(ctx: &Context, id: Id) {
    ctx.data_mut(|d| d.remove::<State>(id));
}
