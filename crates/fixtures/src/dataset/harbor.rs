//! Harbor: a fictional port with vessels, berths and port calls.

use crate::clock::{clock_now, utc};
use crate::rng::Rng;
use chrono::{DateTime, Duration, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HarborKind {
    Local,
    WarehouseReplica,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vessel {
    pub id: i64,
    pub imo: String,
    pub name: String,
    pub flag_country: String,
    pub gross_tonnage: i64,
    pub built_year: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Berth {
    pub id: i64,
    pub code: String,
    pub length_m: f64,
    pub depth_m: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortCall {
    pub id: i64,
    pub vessel_id: i64,
    pub berth_id: i64,
    pub arrived_at: DateTime<Utc>,
    pub departed_at: Option<DateTime<Utc>>,
    /// Exact decimal text with three fractional digits.
    pub cargo_tons: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Harbor {
    pub kind: HarborKind,
    pub vessels: Vec<Vessel>,
    pub berths: Vec<Berth>,
    pub port_calls: Vec<PortCall>,
}

const VESSEL_NAMES: &[&str] = &[
    "Adriatic Dawn",
    "Nordlicht",
    "Sveti Jurij",
    "Mare Nostrum",
    "Capo Verde",
    "Triglav Star",
    "Bora",
    "Piran Spirit",
    "Karst Wind",
    "Soča",
];
const FLAGS: &[&str] = &["Slovenia", "Italy", "Croatia", "Malta", "Panama", "Greece"];

#[must_use]
pub fn dataset(kind: HarborKind) -> Harbor {
    let (seed, vessel_count, berth_count, call_count, start) = match kind {
        HarborKind::Local => (0x4841_5242_4F52_0001, 8, 4, 30, utc(2026, 11, 1, 0, 0, 0)),
        HarborKind::WarehouseReplica => {
            (0x4841_5242_4F52_0002, 40, 12, 400, utc(2026, 6, 1, 0, 0, 0))
        }
    };
    let mut rng = Rng::new(seed);
    let clock = clock_now();
    let vessels: Vec<Vessel> = (1..=vessel_count)
        .map(|id| Vessel {
            id,
            imo: format!(
                "IMO{}",
                9_000_000 + id * 137 + i64::try_from(rng.below(90)).unwrap_or(0)
            ),
            name: format!("{} {}", rng.pick(VESSEL_NAMES), id),
            flag_country: (*rng.pick(FLAGS)).to_owned(),
            gross_tonnage: rng.range(1_200, 98_000),
            built_year: rng.range(1988, 2025),
        })
        .collect();
    let berths: Vec<Berth> = (1..=berth_count)
        .map(|id| Berth {
            id,
            code: format!("B{id:02}"),
            length_m: f64::from(i32::try_from(rng.range(1_200, 3_600)).unwrap_or(1_200)) / 10.0,
            depth_m: f64::from(i32::try_from(rng.range(60, 160)).unwrap_or(60)) / 10.0,
        })
        .collect();
    let span = (clock - start).num_seconds() / call_count;
    let mut port_calls = Vec::new();
    for id in 1..=call_count {
        let arrived_at = start
            + Duration::seconds((id - 1) * span + i64::try_from(rng.below(40_000)).unwrap_or(0));
        let stay = Duration::hours(rng.range(6, 72));
        let departed = arrived_at + stay;
        port_calls.push(PortCall {
            id,
            vessel_id: rng.range(1, vessel_count),
            berth_id: rng.range(1, berth_count),
            arrived_at,
            departed_at: if departed > clock {
                None
            } else {
                Some(departed)
            },
            cargo_tons: format!("{}.{:03}", rng.range(0, 60_000), rng.range(0, 999)),
        });
    }
    Harbor {
        kind,
        vessels,
        berths,
        port_calls,
    }
}
