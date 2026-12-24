use std::path::{Path, PathBuf};
use std::time::Instant;

use lrs_sensors::{Group, GroupKind, Kind, Snapshot};
use lrs_theme::{ANIMATION, MAX_SHIFT, Scene, Theme};

fn group(id: &str, kind: GroupKind, sensors: &[(&str, Kind, f64)]) -> Group {
    let mut group = Group::new(id, kind, id);
    for &(id, kind, value) in sensors {
        group.number(id, id, kind, Some(value));
    }
    group
}

/// The default theme at rest, with these loads and memory sizes.
fn default_theme([cpu, gpu, memory]: [f64; 3], [used, total]: [f64; 2]) -> Scene {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes/default");
    let theme = Theme::load(&folder, &Path::new(&windows).join("Fonts")).unwrap();
    let mut scene = Scene::new(theme, lrs_lcd::models()[0].info).unwrap();
    let snapshot = Snapshot {
        groups: vec![
            group(
                "cpu",
                GroupKind::Cpu,
                &[
                    ("load/total", Kind::Load, cpu),
                    ("clock/effective", Kind::Clock, 4000.0),
                ],
            ),
            group(
                "gpu0",
                GroupKind::Gpu,
                &[
                    ("load/total", Kind::Load, gpu),
                    ("temp/core", Kind::Temperature, 51.0),
                    ("clock/core", Kind::Clock, 727.0),
                ],
            ),
            group(
                "memory",
                GroupKind::Memory,
                &[
                    ("load", Kind::Load, memory),
                    ("used", Kind::Data, used),
                    ("total", Kind::Data, total),
                ],
            ),
        ],
        diagnostics: vec![],
    };
    assert!(scene.missing(&snapshot).is_empty());

    let now = Instant::now();
    scene.set_values(&snapshot, now);
    scene.render(now);
    scene.render(now + ANIMATION);
    scene
}

#[test]
fn default_theme_keeps_its_picture() {
    let scene = default_theme([50.0, 25.0, 75.0], [12e9, 16e9]);
    let picture = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("default-theme.png");
    scene.frame().write_png(&picture).unwrap();

    for (x, y, color) in [
        (159, 140, [0x46, 0xa0, 0xff]),
        (160, 140, [0x22, 0x27, 0x34]),
        (89, 270, [0x5a, 0xdc, 0x8c]),
        (90, 270, [0x22, 0x27, 0x34]),
        (229, 400, [0xff, 0x96, 0x46]),
        (230, 400, [0x22, 0x27, 0x34]),
        (0, 0, [0x0c, 0x0e, 0x14]),
    ] {
        assert_eq!(scene.frame().pixel(x, y), color, "({x}, {y})");
    }
}

#[test]
fn default_theme_has_room_to_shift() {
    let scene = default_theme([100.0; 3], [200e9; 2]);
    let frame = scene.frame();
    let (width, height) = (frame.size().width, frame.size().height);
    let margin = MAX_SHIFT as u16;
    for y in 0..height {
        for x in 0..width {
            let is_inside =
                (margin..width - margin).contains(&x) && (margin..height - margin).contains(&y);
            let is_background = frame.pixel(x, y) == [0x0c, 0x0e, 0x14];
            assert!(is_inside || is_background, "({x}, {y})");
        }
    }
}
