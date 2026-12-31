# lrs-sensors

Reads the hardware sensors of a Windows PC: processor, graphics card, memory, disks, network and processes. A part of [lil-rusty-screen](https://github.com/LilConsul/lil-rusty-screen), a small
system monitor for USB smart screens.

```sh
cargo add lrs-sensors
```

```rust
use std::{thread, time::Duration};

use lrs_sensors::{Options, Sensors, default_collectors};

let sensors = Sensors::start(default_collectors(&Options::default()));
// Rates need two samples.
thread::sleep(Duration::from_secs(3));
for group in sensors.snapshot().groups {
    println!("{}", group.name);
    for sensor in group.sensors {
        println!("  {}/{}: {:?} {}", group.id, sensor.id, sensor.value, sensor.kind.unit());
    }
}
```

- Only Windows has sensors. Elsewhere the list is empty.
- `Options::gpu_power_watts` reads the power of an NVIDIA card in watts. It loads NVML, which costs about 20 MB of memory,
  so it is off by default.
- The feature `serde` makes the readings serializable.

The version is 0.1, so the interface may still change.

## License

[GPL-3.0-or-later](https://github.com/LilConsul/lil-rusty-screen/blob/main/LICENSE)
