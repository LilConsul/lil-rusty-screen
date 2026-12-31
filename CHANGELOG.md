# Changelog

What is new for people who use the program. Every pull request is listed on the
[releases](https://github.com/LilConsul/lil-rusty-screen/releases).

## 0.2.0

The program now tells you about new versions and installs them when you agree. The installer has a new look, long lists of themes are easier to search, and the monitor uses less of the processor.

### Before you update

- Version 0.1.0 cannot update itself. Download the installer below and run it once. Your themes and settings stay. (#83, #85)

### New

- **Updates.** The menu next to the clock and the header of the editor show when there is a new version, and install it when you choose that. The portable version opens the download page instead. The programs ask GitHub once a day, and you can turn that off in *Settings*. (#83)
- **Search in themes.** A field on the page *Themes* finds a theme by its name, folder, description, author or repository. You can also hide the themes of a repository, or your own. (#79)
- **Change the theme in the editor.** The name of the open theme in the header now opens a list of your themes. (#82)

### Better

- **A new installer.** Everything to choose is on one screen: the folder, *Start with Windows* and a shortcut on the desktop. It speaks English, Ukrainian, Russian and Polish. On a first installation, *Start with Windows* is already turned on, and you can turn it off there. (#85)
- **Less work for the processor.** In our measurements with one theme, the monitor needed 18 to 36 % less processor time than before. How much you gain depends on the PC and the theme. (#78)
- **A tidier editor.** The header has two rows: one for the program, and one for the open theme. (#82)

### For developers

- The libraries on crates.io now have READMEs, and `lrs-sensors`, `lrs-lcd` and `lrs-theme` have examples in them. (#80)
- `lrs-update` is a new package that finds and installs new releases of this program. (#83)

## 0.1.0

The first release: a monitor that draws the sensors of a Windows PC on a Turing Smart Screen 3.5", an editor for its
themes, and an installer.
