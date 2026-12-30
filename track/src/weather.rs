//! Weather and its effect on grip, rolling resistance and aero.
//!
//! The model is deliberately physical-but-cheap:
//!
//! - track **wetness** interpolates each surface between its dry and wet grip;
//! - **standing water** reduces grip further as speed rises (aquaplaning);
//! - **track temperature** moves grip along a simple tyre working-window curve;
//! - **wind** enters the aerodynamic force as relative air velocity;
//! - **air density** scales drag and downforce.

use glam::Vec3;

use crate::surface::{SurfaceKind, SurfaceProperties};

/// Atmospheric and track conditions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    /// Track wetness, `0..=1`. `0` is fully dry, `1` is soaked.
    pub wetness: f32,
    /// Normalized rain intensity, `0..=1` (visual/legacy compatibility).
    pub rain_intensity: f32,
    /// Physical rainfall rate in mm/h. Drives surface wetness when hydrology is active.
    pub rain_rate_mm_h: f32,
    /// Snow fraction of precipitation, `0..=1` (`0` rain, `1` snow).
    pub snow_fraction: f32,
    /// Air temperature, °C.
    pub air_temperature_c: f32,
    /// Track-surface temperature, °C. The world evolves this toward the sun
    /// equilibrium while it runs; use [`Self::with_sun`] with `0 W/m²` when a
    /// fixed condition is wanted.
    pub track_temperature_c: f32,
    /// Sun intensity, W/m². `0` is shade or a night session, and the road then
    /// sits at the air temperature.
    pub sun_w_m2: f32,
    /// Time constant of the road's heat capacity, seconds.
    pub track_time_constant_s: f32,
    /// Wind velocity in the physics frame, m/s. Use `+X` for a wind blowing to
    /// the right.
    pub wind: Vec3,
    /// Global multiplier on tyre grip, for assists, rule sets or debugging.
    pub grip_scale: f32,
    /// Air density, kg/m³.
    pub air_density_kg_m3: f32,
    /// Fog density hint, `0..=1`. Not used by the physics solver.
    pub fog_density: f32,
    /// Relative humidity, `0..=1`. Used for humid-air density and surface drying.
    pub relative_humidity: f32,
    /// Sea-level pressure (QNH), hPa. `0` keeps the legacy fixed-density model.
    pub pressure_hpa: f32,
    /// When true, `advance_surface(dt)` evolves `wetness` from rainfall and evaporation.
    /// Existing snapshot-style `Weather::wet` keeps this off for deterministic tests.
    pub hydrology_active: bool,
    /// Peak gust amplitude, m/s added to (or removed from) the mean wind speed.
    /// `0` keeps the steady `wind` field. Gusts are deterministic in time/position.
    pub wind_gust_mps: f32,
    /// Period of the dominant gust cycle, seconds. `<= 0` falls back to 6 s.
    pub wind_gust_period_s: f32,
    /// Standing-water fill fraction, `0..=1`, applied to authored puddle patches.
    /// Hydrated puddles fill with rain and drain slowly after it stops.
    pub puddle_fill: f32,
    /// Snow cover on the racing surface, `0..=1`. Accumulates below freezing
    /// and melts with warmth, sun and wind; costs grip and raises AI caution.
    pub snow_cover: f32,
}

impl Default for Weather {
    fn default() -> Self {
        Self::dry()
    }
}

impl Weather {
    pub fn dry() -> Self {
        Self {
            wetness: 0.0,
            rain_intensity: 0.0,
            rain_rate_mm_h: 0.0,
            snow_fraction: 0.0,
            // 32 °C for both air and track: the default world is warm, which
            // matches `BrakeSpec::ambient_c` so a car that never gets its own
            // weather still starts where the brake/tyre model expects.
            air_temperature_c: 32.0,
            track_temperature_c: 32.0,
            // Bright but not tropical: a sunny afternoon. The road is slow to
            // follow it, which is the whole point of the time constant.
            sun_w_m2: 800.0,
            track_time_constant_s: 1_800.0,
            wind: Vec3::ZERO,
            grip_scale: 1.0,
            air_density_kg_m3: 1.225,
            fog_density: 0.0,
            relative_humidity: 0.45,
            pressure_hpa: 0.0,
            hydrology_active: false,
            wind_gust_mps: 0.0,
            wind_gust_period_s: 6.0,
            puddle_fill: 1.0,
            snow_cover: 0.0,
        }
    }

    /// A wet session. `rain` in `0..=1` controls both rain intensity and the
    /// resulting track wetness (a soaked track after sustained rain).
    pub fn wet(rain: f32) -> Self {
        let rain = finite_clamp(rain, 0.0, 1.0, 0.0);
        Self {
            wetness: 0.55 + 0.45 * rain,
            rain_intensity: rain,
            air_temperature_c: 16.0,
            track_temperature_c: 18.0,
            grip_scale: 1.0,
            ..Self::dry()
        }
    }

    pub fn with_wetness(mut self, wetness: f32) -> Self {
        self.wetness = finite_clamp(wetness, 0.0, 1.0, 0.0);
        self
    }

    pub fn with_rain(mut self, rain: f32) -> Self {
        self.rain_intensity = finite_clamp(rain, 0.0, 1.0, 0.0);
        self
    }

    /// Enable dynamic surface hydrology and set a physical rain rate (mm/h).
    pub fn with_rain_rate(mut self, rain_rate_mm_h: f32, snow_fraction: f32) -> Self {
        self.rain_rate_mm_h = finite_clamp(rain_rate_mm_h, 0.0, 200.0, 0.0);
        self.snow_fraction = finite_clamp(snow_fraction, 0.0, 1.0, 0.0);
        if !self.hydrology_active {
            // A session that just enabled live hydrology starts with no
            // standing water or snow until the weather puts it there.
            self.puddle_fill = 0.0;
            self.snow_cover = 0.0;
        }
        self.hydrology_active = true;
        self.rain_intensity = (self.rain_rate_mm_h / 50.0).sqrt().clamp(0.0, 1.0);
        self
    }

    /// Enable humid-air density from sea-level pressure and relative humidity.
    pub fn with_atmosphere(mut self, pressure_hpa: f32, relative_humidity: f32) -> Self {
        self.pressure_hpa = finite_clamp(pressure_hpa, 850.0, 1080.0, 1013.25);
        self.relative_humidity = finite_clamp(relative_humidity, 0.0, 1.0, 0.45);
        self
    }

    pub fn with_puddle_fill(mut self, puddle_fill: f32) -> Self {
        self.puddle_fill = finite_clamp(puddle_fill, 0.0, 1.0, 1.0);
        self
    }

    pub fn with_snow_cover(mut self, snow_cover: f32) -> Self {
        self.snow_cover = finite_clamp(snow_cover, 0.0, 1.0, 0.0);
        self
    }

    /// Air density at `altitude_m` from temperature, QNH pressure and humidity.
    ///
    /// Falls back to the legacy `base * exp(-h / 8500)` when no pressure is set.
    pub fn air_density_at_altitude(&self, altitude_m: f32) -> f32 {
        if !(self.pressure_hpa.is_finite() && self.pressure_hpa > 0.0) {
            let base = self.air_density_kg_m3.max(0.0);
            return (base * (-altitude_m / 8_500.0).exp()).clamp(0.02, 5.0);
        }
        let h = if altitude_m.is_finite() { altitude_m.clamp(0.0, 20_000.0) } else { 0.0 };
        // ISA pressure ratio at altitude, scaled by the provided sea-level QNH.
        let (t_isa, p_isa) = if h <= 11_000.0 {
            let t = 288.15 - 0.0065 * h;
            (t, 101_325.0 * (t / 288.15_f32).powf(5.255_879))
        } else {
            let t = 216.65;
            let p_trop = 101_325.0 * (t / 288.15_f32).powf(5.255_879);
            (t, p_trop * (-9.80665 * (h - 11_000.0) / (287.052_87 * t)).exp())
        };
        let _ = t_isa;
        let qnh_pa = (self.pressure_hpa * 100.0).clamp(50_000.0, 120_000.0);
        let pressure_pa = p_isa * (qnh_pa / 101_325.0);
        let t_k = (self.air_temperature_c + 273.15).clamp(180.0, 360.0);
        let rh = finite_clamp(self.relative_humidity, 0.0, 1.0, 0.45);
        // Bolton saturation vapour pressure (hPa) → virtual temperature.
        let t_c = t_k - 273.15;
        let es_hpa = 6.112 * (17.67 * t_c / (t_c + 243.5)).exp();
        let e_pa = rh * es_hpa * 100.0;
        let virtual_t = t_k * (1.0 + 0.608 * (e_pa / pressure_pa).clamp(0.0, 0.2));
        (pressure_pa / (287.052_87 * virtual_t)).clamp(0.02, 5.0)
    }

    /// Advance surface wetness for `dt` seconds: rainfall soaks, sun/wind/humidity dry.
    ///
    /// Deterministic and cheap; does nothing unless `hydrology_active`.
    pub fn advance_surface(&mut self, dt: f32) {
        if !self.hydrology_active || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let liquid = self.rain_rate_mm_h.max(0.0) * (1.0 - self.snow_fraction.clamp(0.0, 1.0));
        if liquid > 0.02 {
            let target = (0.25 + 0.75 * (liquid / 42.0).clamp(0.0, 1.0).sqrt()).clamp(0.0, 1.0);
            let rate = 0.00045 + 0.000035 * liquid;
            let step = (rate * dt).max(0.0);
            let w = self.wetness.clamp(0.0, 1.0);
            self.wetness = if w < target { (w + step).min(target) } else { (w - step).max(target) };
        } else {
            let sun = (self.sun_w_m2 / 800.0).clamp(0.0, 1.2);
            let wind = Vec3::new(self.wind.x, 0.0, self.wind.z).length();
            let dry = 0.000010 * (0.45 + sun * 0.9) * (0.5 + wind / 10.0)
                * (1.25 - self.relative_humidity.clamp(0.0, 1.0) * 0.7);
            self.wetness = (self.wetness - dry * dt).max(0.0);
        }
        self.rain_intensity = (self.rain_rate_mm_h.max(0.0) / 50.0).sqrt().clamp(0.0, 1.0);

        // Standing water fills once the surface is soaked and drains slowly
        // afterwards (puddles dry slower than the thin film).
        let sun = (self.sun_w_m2 / 800.0).clamp(0.0, 1.2);
        let rain_factor = (liquid / 8.0).clamp(0.0, 1.0);
        let fill_target =
            (((self.wetness.clamp(0.0, 1.0) - 0.25) / 0.60).clamp(0.0, 1.0) * rain_factor);
        let fill_step = if self.puddle_fill < fill_target {
            (0.00050 + 0.00002 * liquid) * dt
        } else {
            0.00004 * (0.35 + sun * 0.8) * dt
        };
        let fill = self.puddle_fill.clamp(0.0, 1.0);
        self.puddle_fill = if fill < fill_target {
            (fill + fill_step).min(fill_target)
        } else {
            (fill - fill_step).max(fill_target)
        };

        // Snow accumulates below freezing and melts once the air is above it.
        let solid = self.rain_rate_mm_h.max(0.0) * self.snow_fraction.clamp(0.0, 1.0);
        if solid > 0.05 && self.air_temperature_c <= 2.0 {
            let accumulation = (solid / 25.0).min(1.5) * 0.00080 * dt;
            self.snow_cover = (self.snow_cover.clamp(0.0, 1.0) + accumulation).min(1.0);
        } else {
            let warmth = (self.air_temperature_c.max(0.0) / 10.0) * 0.00010;
            let wind = Vec3::new(self.wind.x, 0.0, self.wind.z).length();
            let melt = (warmth + sun * 0.00007 + wind * 0.000004) * dt;
            self.snow_cover = (self.snow_cover.clamp(0.0, 1.0) - melt).max(0.0);
        }
    }

    pub fn with_temperatures(mut self, air_c: f32, track_c: f32) -> Self {
        self.air_temperature_c = if air_c.is_finite() { air_c } else { 22.0 };
        self.track_temperature_c = if track_c.is_finite() { track_c } else { 32.0 };
        self
    }

    /// Sun intensity and the road's heat response, W/m² and seconds.
    pub fn with_sun(mut self, sun_w_m2: f32, time_constant_s: f32) -> Self {
        self.sun_w_m2 = if sun_w_m2.is_finite() {
            sun_w_m2.clamp(0.0, 1_400.0)
        } else {
            0.0
        };
        self.track_time_constant_s = if time_constant_s.is_finite() {
            time_constant_s.clamp(1.0, 3_600.0)
        } else {
            1_800.0
        };
        self
    }

    /// Temperature a sunny road settles at, °C.
    ///
    /// A wet road tracks the air almost exactly; a dry one absorbs the sun and
    /// sits well above it, which is why the racing line is sticky on a hot
    /// afternoon. Negative sun (never in practice) is ignored.
    pub fn sun_equilibrium_temperature_c(&self) -> f32 {
        let sun = if self.sun_w_m2.is_finite() {
            self.sun_w_m2.clamp(0.0, 1_400.0)
        } else {
            0.0
        };
        // ~20 deg of excess at full sun on dry asphalt. Wind strips the
        // surface boundary layer so a breezy day runs cooler; rain cools the
        // road directly by evaporation and advection. Both terms are exactly
        // zero by default (still air, no rain), preserving the old curve.
        let dry = (1.0 - self.wetness.clamp(0.0, 1.0)).max(0.0);
        let wind_speed = self.wind.length().max(0.0);
        let wind_cooling = 1.0 + wind_speed * 0.022;
        let liquid_rain = self.rain_rate_mm_h.max(0.0) * (1.0 - self.snow_fraction.clamp(0.0, 1.0));
        let rain_cooling = (liquid_rain / 40.0).min(1.5) * 2.4
            * (0.4 + 0.6 * self.wetness.clamp(0.0, 1.0));
        self.air_temperature_c + sun * 0.025 * dry / wind_cooling - rain_cooling
    }

    /// Temperature a component sitting in the open should relax toward, °C.
    ///
    /// Brakes and the engine exchange with the *air*, while the tyres exchange
    /// with the *road*, which can be far colder on a winter morning. Both can
    /// be below zero; nothing here clamps at the freezing point, because a
    /// frozen tyre is a physical state and not an error.
    pub fn ambient_c(&self, on_the_road: bool) -> f32 {
        if on_the_road {
            self.track_temperature_c
        } else {
            self.air_temperature_c
        }
    }

    pub fn with_wind(mut self, wind: Vec3) -> Self {
        self.wind = if wind.is_finite() { wind } else { Vec3::ZERO };
        self
    }

    /// Add deterministic gusts of `amplitude_mps` on a `period_s` cycle.
    pub fn with_wind_gust(mut self, amplitude_mps: f32, period_s: f32) -> Self {
        self.wind_gust_mps = finite_clamp(amplitude_mps, 0.0, 25.0, 0.0);
        self.wind_gust_period_s = finite_clamp(period_s, 0.4, 120.0, 6.0);
        self
    }

    /// Effective wind vector at a point and time, including deterministic gusts.
    ///
    /// Gusts modulate speed along the mean wind direction with a multi-frequency
    /// travelling wave, so an entire track feels gusts roll through instead of
    /// every car seeing the same random jitter. At `wind_gust_mps == 0` this is
    /// bit-identical to `self.wind`.
    pub fn wind_at(&self, position: Vec3, time_s: f32) -> Vec3 {
        if !(self.wind_gust_mps.is_finite() && self.wind_gust_mps > 0.0) {
            return self.wind;
        }
        let speed = self.wind.length();
        if !(speed.is_finite() && speed > 0.05) || !time_s.is_finite() {
            return self.wind;
        }
        let period = self.wind_gust_period_s.max(0.4);
        let omega = std::f32::consts::TAU / period;
        // Spatial phase makes the gust front travel across the track.
        let phase = position.x * 0.045 + position.z * 0.052;
        let wave = 0.58 * (omega * time_s + phase).sin()
            + 0.27 * ((omega * 2.37) * time_s - phase * 1.7).sin()
            + 0.15 * ((omega * 0.61) * time_s + phase * 0.6).sin();
        let gust_speed = (speed + self.wind_gust_mps * wave).clamp(0.0, 120.0);
        self.wind * (gust_speed / speed)
    }

    pub fn with_grip_scale(mut self, grip_scale: f32) -> Self {
        self.grip_scale = finite_clamp(grip_scale, 0.0, 4.0, 1.0);
        self
    }

    /// 沥青路面当前的抓地倍率，相对干燥：干湿插值再乘全局 `grip_scale`。
    ///
    /// AI 的规划器拿它当「路面还剩多少抓地」：干地 `1.0`、大雨约 `0.72`。
    /// 用沥青而不是逐点表面，是因为 AI 的赛车线本来就在路面上；轮子压到
    /// 草地/砾石时是恢复逻辑的事，不是规划包络的事。
    pub fn road_grip_factor(&self) -> f32 {
        let asphalt = SurfaceKind::Asphalt.properties();
        let dry = asphalt.dry_grip.max(1.0e-3);
        let wet = asphalt.wet_grip.max(0.0);
        let wetness = if self.wetness.is_finite() {
            self.wetness.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let surface = (dry + (wet - dry) * wetness) / dry;
        let scale = if self.grip_scale.is_finite() {
            self.grip_scale.clamp(0.0, 4.0)
        } else {
            1.0
        };
        // Include the tyre working window so AI planning slows on a cold
        // morning or a scorched surface. Normalised to the 32 deg default so
        // the dry benchmark grip stays exactly 1.0.
        let reference_temp_grip = track_temperature_grip(32.0);
        let temp_factor = if reference_temp_grip > 0.0 {
            track_temperature_grip(self.track_temperature_c) / reference_temp_grip
        } else {
            1.0
        };
        let snow = (1.0 - 0.38 * self.snow_cover.clamp(0.0, 1.0)).max(0.4);
        (surface * scale * temp_factor * snow).clamp(0.1, 2.0)
    }

    pub fn with_air_density(mut self, density_kg_m3: f32) -> Self {
        self.air_density_kg_m3 = finite_clamp(density_kg_m3, 0.0, 5.0, 1.225);
        self
    }

    /// Clamp every field to a sane range. Used when weather is assigned.
    pub fn clamped(mut self) -> Self {
        self.wetness = finite_clamp(self.wetness, 0.0, 1.0, 0.0);
        self.rain_intensity = finite_clamp(self.rain_intensity, 0.0, 1.0, 0.0);
        self.air_temperature_c = finite_clamp(self.air_temperature_c, -60.0, 70.0, 22.0);
        self.track_temperature_c = finite_clamp(self.track_temperature_c, -60.0, 120.0, 32.0);
        self.sun_w_m2 = finite_clamp(self.sun_w_m2, 0.0, 1_400.0, 800.0);
        self.track_time_constant_s =
            finite_clamp(self.track_time_constant_s, 1.0, 3_600.0, 1_800.0);
        self.grip_scale = finite_clamp(self.grip_scale, 0.0, 4.0, 1.0);
        self.air_density_kg_m3 = finite_clamp(self.air_density_kg_m3, 0.0, 5.0, 1.225);
        self.fog_density = finite_clamp(self.fog_density, 0.0, 1.0, 0.0);
        self.rain_rate_mm_h = finite_clamp(self.rain_rate_mm_h, 0.0, 200.0, 0.0);
        self.snow_fraction = finite_clamp(self.snow_fraction, 0.0, 1.0, 0.0);
        self.relative_humidity = finite_clamp(self.relative_humidity, 0.0, 1.0, 0.45);
        self.wind_gust_mps = finite_clamp(self.wind_gust_mps, 0.0, 25.0, 0.0);
        self.wind_gust_period_s = finite_clamp(self.wind_gust_period_s, 0.4, 120.0, 6.0);
        self.puddle_fill = finite_clamp(self.puddle_fill, 0.0, 1.0, 1.0);
        self.snow_cover = finite_clamp(self.snow_cover, 0.0, 1.0, 0.0);
        self.pressure_hpa = if self.pressure_hpa.is_finite() && self.pressure_hpa > 0.0 {
            self.pressure_hpa.clamp(850.0, 1080.0)
        } else {
            0.0
        };
        if !self.wind.is_finite() {
            self.wind = Vec3::ZERO;
        }
        self
    }

    /// Linear blend, used by weather transitions.
    pub fn lerp(from: &Weather, to: &Weather, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let m = |a: f32, b: f32| a + (b - a) * t;
        Self {
            wetness: m(from.wetness, to.wetness),
            rain_intensity: m(from.rain_intensity, to.rain_intensity),
            rain_rate_mm_h: m(from.rain_rate_mm_h, to.rain_rate_mm_h),
            snow_fraction: m(from.snow_fraction, to.snow_fraction),
            air_temperature_c: m(from.air_temperature_c, to.air_temperature_c),
            track_temperature_c: m(from.track_temperature_c, to.track_temperature_c),
            sun_w_m2: m(from.sun_w_m2, to.sun_w_m2),
            track_time_constant_s: m(from.track_time_constant_s, to.track_time_constant_s),
            wind: from.wind.lerp(to.wind, t),
            grip_scale: m(from.grip_scale, to.grip_scale),
            air_density_kg_m3: m(from.air_density_kg_m3, to.air_density_kg_m3),
            fog_density: m(from.fog_density, to.fog_density),
            relative_humidity: m(from.relative_humidity, to.relative_humidity),
            pressure_hpa: if from.pressure_hpa <= 0.0 || to.pressure_hpa <= 0.0 {
                0.0
            } else {
                m(from.pressure_hpa, to.pressure_hpa)
            },
            hydrology_active: from.hydrology_active || to.hydrology_active,
            wind_gust_mps: m(from.wind_gust_mps, to.wind_gust_mps),
            wind_gust_period_s: m(from.wind_gust_period_s, to.wind_gust_period_s),
            puddle_fill: m(from.puddle_fill, to.puddle_fill),
            snow_cover: m(from.snow_cover, to.snow_cover),
        }
    }

    /// Combined tyre-grip factor for one surface, speed and standing-water depth.
    pub fn grip(&self, surface: &SurfaceProperties, speed_mps: f32, water_depth_m: f32) -> f32 {
        self.grip_for_wheel(surface, speed_mps, water_depth_m, 0.0)
    }

    /// Grip for one wheel, including the water film it is carrying.
    ///
    /// The standing water under the tyre is only half the story: a tyre with a
    /// film on it has to displace that too, and the film is what actually
    /// lifts the contact patch off the road. `water_film_mm` is the thickness
    /// the wheel picked up from previous contact.
    pub fn grip_for_wheel(
        &self,
        surface: &SurfaceProperties,
        speed_mps: f32,
        water_depth_m: f32,
        water_film_mm: f32,
    ) -> f32 {
        let wetness = self.wetness.clamp(0.0, 1.0);
        let base = surface.dry_grip + (surface.wet_grip - surface.dry_grip) * wetness;

        let temperature = track_temperature_grip(self.track_temperature_c);
        // The film is the water the tyre itself is holding, which is the part
        // that can seal the contact patch and lift it.
        let effective_water_m = (water_depth_m.max(0.0) + water_film_mm.max(0.0) * 0.001).max(0.0);
        let aquaplaning = aquaplaning_factor(speed_mps, effective_water_m);

        let snow = (1.0 - 0.42 * self.snow_cover.clamp(0.0, 1.0)).max(0.35);
        (base * temperature * self.grip_scale * aquaplaning * snow).clamp(0.01, 2.5)
    }

    /// Dynamic water film thickness a tyre reaches in the steady state, mm.
    ///
    /// The tread only sees water for the short time it is in the contact
    /// patch, and that dwell time shrinks with speed, so a faster tyre picks up
    /// less; load and a cold, soft tyre both hold on to more. The steady state
    /// is the balance of the two, which is what a rolling tyre settles at.
    pub fn water_film_mm(
        &self,
        speed_mps: f32,
        water_depth_m: f32,
        load_n: f32,
        tyre_c: f32,
    ) -> f32 {
        let water_mm = (water_depth_m.max(0.0) * 1000.0).clamp(0.0, 200.0);
        if water_mm <= 0.0 {
            return 0.0;
        }
        let speed = speed_mps.abs().max(0.5);
        let load = (load_n / 4_000.0).clamp(0.0, 4.0);
        // Dwell time in the contact patch falls with speed.
        let dwell = 1.0 / speed.sqrt().clamp(0.5, 12.0);
        // A loaded, cold tyre grips the film; a hot one throws it off.
        let hold = (0.3 + 0.7 * load).clamp(0.2, 1.5) * (1.0 + 0.004 * (60.0 - tyre_c).max(0.0));
        (water_mm * dwell * hold).clamp(0.0, water_mm)
    }

    /// Rolling-resistance coefficient after rain and standing water.
    pub fn rolling_resistance(&self, surface: &SurfaceProperties, water_depth_m: f32) -> f32 {
        let wetness = self.wetness.clamp(0.0, 1.0);
        let water = water_depth_m.max(0.0);
        (surface.rolling_resistance * (1.0 + 0.6 * wetness + 40.0 * water)).clamp(0.0, 1.5)
    }
}

/// Tyre working-window curve. Dry racing tyres are happiest around 30–40 °C
/// track temperature; cold and overheated surfaces lose grip.
fn track_temperature_grip(track_c: f32) -> f32 {
    let normalized = (track_c - 35.0) / 45.0;
    let window = 0.78 + 0.22 * (-normalized * normalized).exp();
    // Below freezing the rubber goes glassy and keeps losing grip, down to a
    // winter floor at -30 °C. Zero degrees is not a wall: a cold tyre simply
    // grips badly, exactly like a very hot one.
    let cold = if track_c < 0.0 {
        (1.0 + track_c / 30.0).clamp(0.0, 1.0)
    } else {
        1.0
    };
    (window * cold).clamp(0.35, 1.05)
}

/// Aquaplaning: grip falls with speed and water depth. A 1 cm puddle at
/// 30 m/s keeps roughly 45 % of the dry grip; at 50 m/s it is about 23 %.
fn aquaplaning_factor(speed_mps: f32, water_depth_m: f32) -> f32 {
    let water_mm = water_depth_m.max(0.0) * 1000.0;
    let speed_ratio = (speed_mps.max(0.0) / 30.0).powi(2);
    let severity = water_mm * 0.12 * speed_ratio;
    1.0 / (1.0 + severity)
}

fn finite_clamp(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::SurfaceKind;

    #[test]
    fn dry_grip_beats_wet_grip() {
        let asphalt = SurfaceKind::Asphalt.properties();
        let dry = Weather::dry();
        let wet = Weather::wet(1.0);
        assert!(dry.grip(&asphalt, 30.0, 0.0) > wet.grip(&asphalt, 30.0, 0.0));
    }

    #[test]
    fn asphalt_beats_grass_and_ice() {
        let weather = Weather::dry();
        let asphalt = SurfaceKind::Asphalt.properties();
        let grass = SurfaceKind::Grass.properties();
        let ice = SurfaceKind::Ice.properties();
        assert!(weather.grip(&asphalt, 20.0, 0.0) > weather.grip(&grass, 20.0, 0.0));
        assert!(weather.grip(&grass, 20.0, 0.0) > weather.grip(&ice, 20.0, 0.0));
    }

    #[test]
    fn standing_water_costs_more_grip_at_speed() {
        let asphalt = SurfaceKind::Asphalt.properties();
        let weather = Weather::wet(1.0);
        let slow = weather.grip(&asphalt, 5.0, 0.01);
        let fast = weather.grip(&asphalt, 45.0, 0.01);
        assert!(fast < slow * 0.6, "slow={slow} fast={fast}");
    }

    #[test]
    fn temperature_curve_peaks_near_working_window() {
        let at_35 = track_temperature_grip(35.0);
        let at_0 = track_temperature_grip(0.0);
        let at_90 = track_temperature_grip(90.0);
        assert!(at_35 > at_0);
        assert!(at_35 > at_90);
    }

    #[test]
    fn weather_blend_hits_both_ends() {
        let dry = Weather::dry();
        let wet = Weather::wet(0.8);
        assert_eq!(Weather::lerp(&dry, &wet, 0.0), dry);
        assert_eq!(Weather::lerp(&dry, &wet, 1.0), wet);
        let half = Weather::lerp(&dry, &wet, 0.5);
        assert!((half.wetness - wet.wetness * 0.5).abs() < 1e-6);
    }

    #[test]
    fn wetness_and_water_raise_rolling_resistance() {
        let asphalt = SurfaceKind::Asphalt.properties();
        let dry = Weather::dry().rolling_resistance(&asphalt, 0.0);
        let wet = Weather::wet(1.0).rolling_resistance(&asphalt, 0.0);
        let flooded = Weather::wet(1.0).rolling_resistance(&asphalt, 0.01);
        assert!(wet > dry);
        assert!(flooded > wet);
    }

    #[test]
    fn cold_track_temperatures_lose_grip_without_a_wall_at_zero() {
        let warm = track_temperature_grip(30.0);
        let freezing = track_temperature_grip(0.0);
        let cold = track_temperature_grip(-15.0);
        let arctic = track_temperature_grip(-30.0);
        assert!(warm > freezing, "{warm} vs {freezing}");
        assert!(freezing > cold, "{freezing} vs {cold}");
        assert!(cold > arctic, "{cold} vs {arctic}");
        // A floor, not zero: winter tyres still grip something.
        assert!(arctic > 0.0);
    }

    #[test]
    fn ambient_c_picks_air_for_open_parts_and_road_for_tyres() {
        let winter = Weather::dry().with_temperatures(-12.0, -20.0).clamped();
        assert!((winter.ambient_c(false) - (-12.0)).abs() < 1e-6);
        assert!((winter.ambient_c(true) - (-20.0)).abs() < 1e-6);
        // Nonsense falls back to the default world, not to zero.
        let broken = Weather {
            air_temperature_c: f32::NAN,
            track_temperature_c: f32::NAN,
            ..Weather::dry()
        }
        .clamped();
        assert!(broken.air_temperature_c > 0.0);
        assert!(broken.track_temperature_c > 0.0);
    }

    #[test]
    fn rain_rate_soaks_and_dry_weather_recovers_wetness() {
        let mut weather = Weather::dry()
            .with_rain_rate(18.0, 0.0)
            .with_atmosphere(1013.25, 0.90);
        for _ in 0..600 {
            weather.advance_surface(1.0);
        }
        assert!(weather.wetness > 0.5, "wetness={}", weather.wetness);
        let soaked = weather.wetness;
        weather.rain_rate_mm_h = 0.0;
        for _ in 0..600 {
            weather.advance_surface(1.0);
        }
        assert!(weather.wetness < soaked, "surface did not dry");
        // Snapshot-style Weather::wet has hydrology off and stays deterministic.
        let snapshot = Weather::wet(0.8);
        assert!(!snapshot.hydrology_active);
        let mut untouched = snapshot;
        untouched.advance_surface(10.0);
        assert_eq!(untouched, snapshot);
    }

    #[test]
    fn humid_qnh_density_falls_with_altitude_and_humidity() {
        let sea = Weather::dry()
            .with_temperatures(15.0, 15.0)
            .with_atmosphere(1013.25, 0.0);
        let sea_rho = sea.air_density_at_altitude(0.0);
        assert!((sea_rho - 1.225).abs() < 0.01, "sea-level rho={sea_rho}");
        let mountain = sea.air_density_at_altitude(2_000.0);
        assert!(mountain < sea_rho * 0.85, "2 km rho={mountain}");
        let humid = sea.with_atmosphere(1013.25, 1.0);
        assert!(humid.air_density_at_altitude(0.0) < sea_rho, "humid air must be lighter");
        // With no authored QNH, the legacy exponential remains intact.
        let legacy = Weather::dry().air_density_at_altitude(4_500.0);
        assert!((legacy - 0.716).abs() < 0.01, "legacy rho={legacy}");
    }

    #[test]
    fn wind_gusts_are_deterministic_and_travel_with_position() {
        let calm = Weather::dry().with_wind(Vec3::new(4.0, 0.0, 0.0));
        assert_eq!(calm.wind_at(Vec3::ZERO, 3.0), calm.wind);

        let gusty = calm.with_wind_gust(3.0, 5.0);
        let a = gusty.wind_at(Vec3::new(10.0, 0.0, 20.0), 3.0);
        let b = gusty.wind_at(Vec3::new(10.0, 0.0, 20.0), 3.0);
        assert_eq!(a, b, "same input must be bit-identical");
        assert!(a.x >= 0.0 && a.y == 0.0 && a.z == 0.0, "gust stays along wind: {a:?}");
        let farside = gusty.wind_at(Vec3::new(260.0, 0.0, 20.0), 3.0);
        assert!((a.x - farside.x).abs() > 0.05, "gust front should travel across track");
    }

    #[test]
    fn puddles_fill_in_rain_and_drain_when_dry() {
        let mut weather = Weather::dry().with_rain_rate(30.0, 0.0);
        assert_eq!(weather.puddle_fill, 0.0, "hydrology starts drained");
        for _ in 0..1200 {
            weather.advance_surface(1.0);
        }
        let filled = weather.puddle_fill;
        assert!(filled > 0.3, "rain should fill puddles: {filled}");
        weather.rain_rate_mm_h = 0.0;
        for _ in 0..1200 {
            weather.advance_surface(1.0);
        }
        assert!(weather.puddle_fill < filled, "standing water should drain");
    }

    #[test]
    fn snow_accumulates_below_freezing_and_melts_in_warmth() {
        let mut cold = Weather::dry()
            .with_rain_rate(20.0, 1.0)
            .with_temperatures(-3.0, -2.0);
        for _ in 0..900 {
            cold.advance_surface(1.0);
        }
        let cover = cold.snow_cover;
        assert!(cover > 0.3, "snow should settle: {cover}");
        cold.rain_rate_mm_h = 0.0;
        cold.air_temperature_c = 12.0;
        cold.track_temperature_c = 12.0;
        cold.sun_w_m2 = 700.0;
        for _ in 0..1800 {
            cold.advance_surface(1.0);
        }
        assert!(cold.snow_cover < cover * 0.8, "warmth should melt snow");
        let mut warm = Weather::dry().with_rain_rate(20.0, 1.0);
        for _ in 0..600 {
            warm.advance_surface(1.0);
        }
        assert_eq!(warm.snow_cover, 0.0, "warm rain is not snow cover");
    }

    #[test]
    fn wind_and_rain_cool_the_road() {
        let still = Weather::dry();
        let breezy = still.with_wind(Vec3::new(12.0, 0.0, 0.0));
        assert!(breezy.sun_equilibrium_temperature_c() < still.sun_equilibrium_temperature_c());
        let mut rainy = still.with_rain_rate(24.0, 0.0).with_wetness(0.9);
        rainy.hydrology_active = false;
        assert!(rainy.sun_equilibrium_temperature_c() < still.sun_equilibrium_temperature_c());
    }
}

#[cfg(test)]
mod ai_grip_tests {
    use super::*;

    #[test]
    fn road_grip_falls_with_wetness_and_follows_the_global_scale() {
        assert!((Weather::dry().road_grip_factor() - 1.0).abs() < 1.0e-6);
        let wet = Weather::wet(1.0).road_grip_factor();
        assert!((0.65..0.80).contains(&wet), "full wet grip factor {wet}");
        let scaled = Weather::dry().with_grip_scale(0.5).road_grip_factor();
        assert!((scaled - 0.5).abs() < 1.0e-6);
        // 脏数据不产生 0 或 NaN 包络。
        let broken = Weather {
            wetness: f32::NAN,
            grip_scale: f32::NAN,
            ..Weather::dry()
        };
        assert!(broken.road_grip_factor().is_finite());
    }

    #[test]
    fn ai_grip_follows_the_tyre_temperature_window() {
        let base = Weather::dry().road_grip_factor();
        let cold = Weather::dry()
            .with_temperatures(0.0, 0.0)
            .road_grip_factor();
        let hot = Weather::dry()
            .with_temperatures(32.0, 80.0)
            .road_grip_factor();
        assert!(cold < base, "cold road should slow AI: {cold} vs {base}");
        assert!(hot < base, "overheated road should slow AI: {hot} vs {base}");
    }

    #[test]
    fn snow_cover_costs_grip_for_cars_and_ai() {
        let dry = Weather::dry();
        let snowy = dry.with_snow_cover(1.0);
        let surface = SurfaceKind::Asphalt.properties();
        assert!(snowy.grip_for_wheel(&surface, 15.0, 0.0, 0.0)
            < dry.grip_for_wheel(&surface, 15.0, 0.0, 0.0));
        assert!(snowy.road_grip_factor() < dry.road_grip_factor());
    }
}
