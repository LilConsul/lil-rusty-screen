use std::path::{Path, PathBuf};
use std::time::Instant;

use lrs_sensors::{Group, GroupKind, Kind, Snapshot};
use lrs_theme::{ANIMATION, Scene, Theme};

fn group(id: &str, kind: GroupKind, sensors: &[(&str, Kind, f64)]) -> Group {
    let mut group = Group::new(id, kind, id);
    for &(id, kind, value) in sensors {
        group.number(id, id, kind, Some(value));
    }
    group
}

#[test]
fn default_theme_keeps_its_picture() {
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
                    ("load/total", Kind::Load, 50.0),
                    ("clock/effective", Kind::Clock, 4000.0),
                ],
            ),
            group(
                "gpu0",
                GroupKind::Gpu,
                &[
                    ("load/total", Kind::Load, 25.0),
                    ("temp/core", Kind::Temperature, 51.0),
                    ("clock/core", Kind::Clock, 727.0),
                ],
            ),
            group(
                "memory",
                GroupKind::Memory,
                &[
                    ("load", Kind::Load, 75.0),
                    ("used", Kind::Data, 12e9),
                    ("total", Kind::Data, 16e9),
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
