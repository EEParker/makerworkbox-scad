//! Trigonometry in degrees, exact at the angles that matter in CAD.
//!
//! `libm` instead of the platform's functions gives the same models on every platform.

use std::f64::consts::FRAC_1_SQRT_2;

const SQRT_3: f64 = 1.732_050_807_568_877_2;

/// The angle without its whole turns, from 0 to below `turn`, with a single rounding.
fn turned(angle: f64, turn: f64) -> f64 {
    if (0.0..turn).contains(&angle) { angle } else { angle - turn * (angle / turn).floor() }
}

/// Sine and cosine of an angle from 0 to 90 degrees. Small angles are the more precise ones, so
/// larger ones are measured from the other axis.
fn quarter(angle: f64) -> (f64, f64) {
    if angle == 30.0 {
        (0.5, SQRT_3 / 2.0)
    } else if angle == 45.0 {
        (FRAC_1_SQRT_2, FRAC_1_SQRT_2)
    } else if angle > 45.0 {
        let (sin, cos) = quarter(90.0 - angle);
        (cos, sin)
    } else {
        libm::sincos(angle.to_radians())
    }
}

/// Sine of an angle in degrees; exact at multiples of 30 and 45.
pub fn sin_degrees(angle: f64) -> f64 {
    let full = turned(angle, 360.0);
    let (negative, half) = if full >= 180.0 { (true, full - 180.0) } else { (false, full) };
    let (value, _) = quarter(if half > 90.0 { 180.0 - half } else { half });
    if negative && value != 0.0 { -value } else { value }
}

/// Cosine of an angle in degrees; exact at multiples of 30 and 45.
pub fn cos_degrees(angle: f64) -> f64 {
    let full = turned(angle, 360.0);
    let (negative, half) = if full >= 180.0 { (true, full - 180.0) } else { (false, full) };
    let (_, value) = quarter(if half > 90.0 { 180.0 - half } else { half });
    if negative != (half > 90.0) && value != 0.0 { -value } else { value }
}

/// Tangent of an angle in degrees; exact at multiples of 30 and 45.
pub fn tan_degrees(angle: f64) -> f64 {
    let half = turned(angle, 180.0);
    let acute = if half > 90.0 { 180.0 - half } else { half };
    let value = if acute == 30.0 {
        SQRT_3 / 3.0
    } else if acute == 45.0 {
        1.0
    } else if acute == 60.0 {
        SQRT_3
    } else if acute == 90.0 {
        // The sign tells from which side the angle comes, as in 90 and 270 degrees.
        return if turned(angle, 360.0) > 180.0 { f64::NEG_INFINITY } else { f64::INFINITY };
    } else {
        libm::tan(acute.to_radians())
    };
    if half > 90.0 { -value } else { value }
}

/// An angle in radians as degrees, as a whole number if that is the exact answer.
fn whole_degrees(radians: f64, is_exact: impl Fn(f64) -> bool) -> f64 {
    let degrees = radians.to_degrees();
    let whole = degrees.round();
    if is_exact(whole) { whole } else { degrees }
}

pub fn asin_degrees(value: f64) -> f64 {
    whole_degrees(libm::asin(value), |angle| sin_degrees(angle) == value)
}

pub fn acos_degrees(value: f64) -> f64 {
    whole_degrees(libm::acos(value), |angle| cos_degrees(angle) == value)
}

pub fn atan_degrees(value: f64) -> f64 {
    whole_degrees(libm::atan(value), |angle| tan_degrees(angle) == value)
}

/// The direction of the point (`x`, `y`). Rounding errors of whole degrees are removed.
pub fn atan2_degrees(y: f64, x: f64) -> f64 {
    let radians = libm::atan2(y, x);
    whole_degrees(radians, |angle| (radians.to_degrees() - angle).abs() < 3e-14)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_angles() {
        assert_eq!([sin_degrees(180.0), cos_degrees(90.0), cos_degrees(-270.0)], [0.0; 3]);
        assert_eq!([sin_degrees(30.0), cos_degrees(60.0), cos_degrees(300.0)], [0.5; 3]);
        assert_eq!([sin_degrees(-90.0), cos_degrees(180.0)], [-1.0; 2]);
        assert_eq!([asin_degrees(0.5), acos_degrees(0.5), atan_degrees(1.0)], [30.0, 60.0, 45.0]);
        assert_eq!([atan2_degrees(-15.0, 15.0), atan2_degrees(0.0, -1.0)], [-45.0, 180.0]);
        assert_eq!([tan_degrees(45.0), tan_degrees(135.0), tan_degrees(0.0)], [1.0, -1.0, 0.0]);
        assert!(acos_degrees(0.5 + 1e-15) != 60.0);
        assert!((sin_degrees(123.4) - 123.4f64.to_radians().sin()).abs() < 1e-15);
        assert!((cos_degrees(-723.4) - 723.4f64.to_radians().cos()).abs() < 1e-14);
    }
}
