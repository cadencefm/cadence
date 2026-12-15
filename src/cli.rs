//! The command line as a value. Nothing here does anything: `main` reads what was
//! asked and composes the parts that do it.

use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

/// What the program was started to do.
#[derive(Debug, Parser)]
#[command(name = "cadence", version, about)]
pub struct Cli {
    /// The folder the editor's own presets, kits and examples are in. What a song
    /// names and does not have beside itself is looked for there.
    #[arg(long, global = true, value_name = "FOLDER")]
    pub data: Option<PathBuf>,

    /// Open no window: the same editor, with nothing attached that draws to a screen.
    #[arg(long)]
    pub headless: bool,

    /// With nothing asked for, the editor opens.
    #[command(subcommand)]
    pub asked: Option<Asked>,
}

#[derive(Debug, Subcommand)]
pub enum Asked {
    /// Render a song to a WAV and leave, with no window and no device.
    Render(Render),
}

#[derive(Debug, Args)]
pub struct Render {
    /// The song's file.
    pub song: PathBuf,

    /// The WAV to write the whole song to, in the place of anything already there.
    pub out: PathBuf,

    /// The sample rate of the WAV.
    #[arg(long, value_name = "HZ", default_value_t = 48_000)]
    pub rate: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_render_names_a_song_and_a_file_and_may_name_a_rate_and_a_folder() {
        let cli = Cli::try_parse_from(["cadence", "render", "song.json", "out.wav"]).unwrap();
        let Some(Asked::Render(render)) = cli.asked else {
            panic!("a render was asked for");
        };
        assert_eq!(render.song, Path::new("song.json"));
        assert_eq!(render.out, Path::new("out.wav"));
        assert_eq!((render.rate, cli.data), (48_000, None));

        let line = [
            "cadence", "render", "a", "b", "--rate", "96000", "--data", "kept",
        ];
        let cli = Cli::try_parse_from(line).unwrap();
        let Some(Asked::Render(render)) = cli.asked else {
            panic!("a render was asked for");
        };
        assert_eq!(render.rate, 96_000);
        assert_eq!(cli.data.as_deref(), Some(Path::new("kept")));
    }

    #[test]
    fn with_nothing_asked_for_the_editor_opens_and_half_a_render_is_refused() {
        let plain = Cli::try_parse_from(["cadence"]).unwrap();
        assert!(plain.asked.is_none() && !plain.headless);
        assert!(
            Cli::try_parse_from(["cadence", "--headless"])
                .unwrap()
                .headless
        );
        assert!(Cli::try_parse_from(["cadence", "render", "song.json"]).is_err());
        assert!(Cli::try_parse_from(["cadence", "render", "a", "b", "--rate", "fast"]).is_err());
    }
}
