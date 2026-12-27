//! Where the main window stands. It opens again where the person left it, as large as they made
//! it, and always where a screen can show it.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, Manager, Monitor, Runtime, WebviewWindowBuilder, Window};

use crate::windows::placed_new;

/// In the data folder. It holds numbers only.
const FILE: &str = "window.json";

/// In points, so that it means the same on a screen with another scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Area {
    /// How much of it lies on the other one.
    fn shared_with(&self, other: &Self) -> f64 {
        let along = |a: f64, a_len: f64, b: f64, b_len: f64| {
            ((a + a_len).min(b + b_len) - a.max(b)).max(0.0)
        };
        along(self.x, self.width, other.x, other.width)
            * along(self.y, self.height, other.y, other.height)
    }
}

/// How the window was left. A maximized window keeps the area it had before.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Kept {
    area: Area,
    maximized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Size {
    width: f64,
    height: f64,
}

/// How the window opens. Without a position the system puts it where it puts a new window.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Opening {
    position: Option<(f64, f64)>,
    size: Size,
    maximized: bool,
}

/// The first screen is the main one. A window whose screen is gone opens on that.
fn opening(kept: Option<Kept>, first: Size, least: Size, screens: &[Area]) -> Opening {
    let wanted = kept.map_or(first, |kept| Size {
        width: kept.area.width,
        height: kept.area.height,
    });
    let maximized = kept.is_some_and(|kept| kept.maximized);
    let here = kept.and_then(|kept| {
        screens
            .iter()
            .map(|screen| (screen, screen.shared_with(&kept.area)))
            .filter(|(_, shared)| *shared > 0.0)
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(screen, _)| (screen, kept.area))
    });
    let Some(screen) = here.map(|(screen, _)| screen).or_else(|| screens.first()) else {
        return Opening {
            position: None,
            size: wanted,
            maximized,
        };
    };
    let size = Size {
        width: wanted.width.min(screen.width).max(least.width),
        height: wanted.height.min(screen.height).max(least.height),
    };
    let within =
        |at: f64, length: f64, start: f64, room: f64| at.min(start + room - length).max(start);
    Opening {
        position: here.map(|(screen, area)| {
            (
                within(area.x, size.width, screen.x, screen.width),
                within(area.y, size.height, screen.y, screen.height),
            )
        }),
        size,
        maximized,
    }
}

/// A file that is missing or damaged means a first start.
fn read(file: &Path) -> Option<Kept> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// Written beside it first, so a start never finds half a file.
fn write(file: &Path, kept: &Kept) -> std::io::Result<()> {
    let beside = file.with_extension("json.new");
    std::fs::write(&beside, serde_json::to_vec(kept)?)?;
    std::fs::rename(&beside, file)
}

#[derive(Default)]
struct State {
    file: Option<PathBuf>,
    now: Option<Kept>,
    written: Option<Kept>,
}

/// Follows the main window. Noting where it is costs nothing. The file is written when the person
/// turns to another program and when the window goes.
#[derive(Default)]
pub(crate) struct WindowPlace(Mutex<State>);

impl WindowPlace {
    fn change(&self, how: impl FnOnce(&mut State)) {
        how(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// The window was moved or resized.
    pub(crate) fn note<R: Runtime>(&self, window: &Window<R>) {
        // These are for the moment, and say nothing about how the window looks otherwise.
        if window.is_minimized().unwrap_or(true) || window.is_fullscreen().unwrap_or(true) {
            return;
        }
        let (Ok(at), Ok(size), Ok(scale)) = (
            window.outer_position(),
            window.inner_size(),
            window.scale_factor(),
        ) else {
            return;
        };
        let (at, size) = (at.to_logical::<f64>(scale), size.to_logical::<f64>(scale));
        let area = Area {
            x: at.x,
            y: at.y,
            width: size.width,
            height: size.height,
        };
        let maximized = window.is_maximized().unwrap_or(false);
        self.change(|state| state.now = Some(noted(state.now, area, maximized)));
    }

    pub(crate) fn keep(&self) {
        self.change(|state| {
            let (Some(file), Some(now)) = (&state.file, state.now) else {
                return;
            };
            if state.written == Some(now) {
                return;
            }
            match write(file, &now) {
                Ok(()) => state.written = Some(now),
                Err(error) => {
                    tracing::warn!(kind = ?error.kind(), "the place of the window was not kept");
                }
            }
        });
    }
}

fn noted(before: Option<Kept>, area: Area, maximized: bool) -> Kept {
    Kept {
        area: match before {
            Some(before) if maximized => before.area,
            _ => area,
        },
        maximized,
    }
}

fn area_of(monitor: &Monitor) -> Area {
    let scale = monitor.scale_factor();
    let room = monitor.work_area();
    let at = room.position.to_logical::<f64>(scale);
    let size = room.size.to_logical::<f64>(scale);
    Area {
        x: at.x,
        y: at.y,
        width: size.width,
        height: size.height,
    }
}

/// The screens as they are now, the main one first.
fn screens<R: Runtime>(app: &AppHandle<R>) -> Vec<Area> {
    let main = app.primary_monitor().ok().flatten();
    let all = app.available_monitors().unwrap_or_default();
    main.iter().chain(&all).map(area_of).collect()
}

/// Puts the main window where it was. `config` says how large it is the first time.
pub(crate) fn placed<'a, R: Runtime>(
    builder: WebviewWindowBuilder<'a, R, AppHandle<R>>,
    app: &AppHandle<R>,
    config: &WindowConfig,
) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
    let file = app.path().app_data_dir().ok().map(|dir| dir.join(FILE));
    let kept = file.as_deref().and_then(read);
    app.state::<WindowPlace>().change(|state| {
        *state = State {
            file,
            now: kept,
            written: kept,
        };
    });
    let first = Size {
        width: config.width,
        height: config.height,
    };
    let least = Size {
        width: config.min_width.unwrap_or_default(),
        height: config.min_height.unwrap_or_default(),
    };
    let opening = opening(kept, first, least, &screens(app));
    let builder = builder
        .inner_size(opening.size.width, opening.size.height)
        .maximized(opening.maximized);
    match opening.position {
        Some((x, y)) => builder.position(x, y),
        None => placed_new(builder),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: Size = Size {
        width: 1440.0,
        height: 900.0,
    };
    const LEAST: Size = Size {
        width: 820.0,
        height: 560.0,
    };
    const LAPTOP: Area = area(0.0, 25.0, 1512.0, 957.0);
    const BESIDE: Area = area(1512.0, 0.0, 2560.0, 1440.0);

    const fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    fn left_at(area: Area) -> Option<Kept> {
        Some(Kept {
            area,
            maximized: false,
        })
    }

    #[test]
    fn the_first_start_has_the_usual_size_and_no_place_of_its_own() {
        let opening = opening(None, FIRST, LEAST, &[LAPTOP]);
        assert_eq!((opening.position, opening.size), (None, FIRST));
    }

    #[test]
    fn the_first_window_is_no_larger_than_a_small_screen() {
        let opening = opening(None, FIRST, LEAST, &[area(0.0, 25.0, 1280.0, 775.0)]);
        assert_eq!((opening.size.width, opening.size.height), (1280.0, 775.0));
    }

    #[test]
    fn it_opens_where_it_was_left_also_on_a_second_screen() {
        let left = area(1900.0, 120.0, 1200.0, 800.0);
        let opening = opening(left_at(left), FIRST, LEAST, &[LAPTOP, BESIDE]);
        assert_eq!(opening.position, Some((1900.0, 120.0)));
        assert_eq!((opening.size.width, opening.size.height), (1200.0, 800.0));
    }

    #[test]
    fn it_opens_on_the_main_screen_when_the_other_one_is_gone() {
        let left = area(1900.0, 120.0, 2000.0, 1200.0);
        let opening = opening(left_at(left), FIRST, LEAST, &[LAPTOP]);
        assert_eq!(opening.position, None);
        assert_eq!((opening.size.width, opening.size.height), (1512.0, 957.0));
    }

    #[test]
    fn it_is_moved_so_that_all_of_it_can_be_seen() {
        let left = area(1300.0, -300.0, 1000.0, 700.0);
        let opening = opening(left_at(left), FIRST, LEAST, &[LAPTOP]);
        assert_eq!(opening.position, Some((512.0, 25.0)));
    }

    #[test]
    fn numbers_nobody_can_use_do_no_harm() {
        let left = area(10.0, 30.0, 4.0, -9.0);
        let small = opening(left_at(left), FIRST, LEAST, &[LAPTOP]);
        assert_eq!(small.size, LEAST);
        let huge = area(-1e300, -1e300, 2e300, 2e300);
        let large = opening(left_at(huge), FIRST, LEAST, &[LAPTOP]);
        assert_eq!((large.size.width, large.size.height), (1512.0, 957.0));
        assert_eq!(large.position, Some((0.0, 25.0)));
    }

    #[test]
    fn a_maximized_window_remembers_what_it_was_before() {
        let before = noted(None, area(40.0, 60.0, 1000.0, 700.0), false);
        let kept = noted(Some(before), LAPTOP, true);
        assert_eq!((kept.area, kept.maximized), (before.area, true));
        let again = noted(Some(kept), before.area, false);
        assert_eq!(again, before);
        assert!(opening(Some(kept), FIRST, LEAST, &[LAPTOP]).maximized);
    }

    #[test]
    fn the_file_comes_back_as_it_was_and_a_damaged_one_counts_as_none() {
        let dir = tempfile::tempdir().expect("a folder");
        let file = dir.path().join(FILE);
        assert_eq!(read(&file), None);
        let kept = noted(None, area(40.5, 60.0, 1000.0, 700.0), true);
        write(&file, &kept).expect("written");
        assert_eq!(read(&file), Some(kept));
        std::fs::write(&file, "{\"area\":").expect("written");
        assert_eq!(read(&file), None);
    }
}
