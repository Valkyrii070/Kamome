//! The name of the place a photo was taken, from its coordinates.
//!
//! It is worked out on this computer, from a list of towns that is built
//! into the engine: the coordinates of your photos are never sent anywhere.

use reverse_geocoder::ReverseGeocoder;
use std::sync::OnceLock;

/// Farther than this from any town in the list (at sea, say), a photo gets
/// no place name rather than a misleading one.
const FARTHEST_KM: f64 = 100.0;

fn towns() -> &'static ReverseGeocoder {
    static TOWNS: OnceLock<ReverseGeocoder> = OnceLock::new();
    TOWNS.get_or_init(ReverseGeocoder::new)
}

fn km_between(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la, lb) = (a.0.to_radians(), b.0.to_radians());
    let (dlat, dlon) = (lb - la, (b.1 - a.1).to_radians());
    let h = (dlat / 2.0).sin().powi(2) + la.cos() * lb.cos() * (dlon / 2.0).sin().powi(2);
    2.0 * 6371.0 * h.sqrt().min(1.0).asin()
}

/// The nearest town and its region, such as "Kyoto, Kyoto", with the
/// country's two-letter code. `None` when the coordinates make no sense or
/// no town is near.
pub fn name(lat: f64, lon: f64) -> Option<String> {
    if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
        return None;
    }
    let town = towns().search((lat, lon)).record;
    if km_between((lat, lon), (town.lat, town.lon)) > FARTHEST_KM {
        return None;
    }
    let mut parts = vec![town.name.trim().to_string()];
    let region = town.admin1.trim();
    if !region.is_empty() && region != parts[0] {
        parts.push(region.to_string());
    }
    if !town.cc.trim().is_empty() {
        parts.push(town.cc.trim().to_string());
    }
    Some(parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_town_and_leaves_the_open_sea_unnamed() {
        let paris = name(48.8584, 2.2945).unwrap();
        assert!(paris.ends_with(", FR"), "{paris}");
        let chicago = name(41.8827, -87.6233).unwrap();
        assert!(chicago.starts_with("Chicago") && chicago.ends_with(", US"), "{chicago}");
        // The middle of the South Pacific, and nonsense.
        assert_eq!(name(-48.87, -123.39), None);
        assert_eq!(name(120.0, 10.0), None);
        assert_eq!(name(f64::NAN, 0.0), None);
    }
}
