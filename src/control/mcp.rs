//! `cadence mcp`: the editor's control offered to an agent as a Model Context Protocol
//! server on standard input and output. What is said is decided in
//! [`cadence_wire::mcp`]; this reads the agent's lines, asks the editor through its
//! socket, and writes the answers.

use super::lines::{self, Line};
use cadence_wire::mcp::{self, Editor, Server, Unreachable};
use cadence_wire::{Reply, Request};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

/// The editor of a session, reached through its socket: connected when first asked,
/// and again after the connection is lost, so an editor started after the server is
/// still reached.
pub struct Session {
    folder: PathBuf,
    #[cfg(unix)]
    dialed: Option<super::dial::Dialed>,
}

impl Session {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            #[cfg(unix)]
            dialed: None,
        }
    }
}

impl Editor for Session {
    #[cfg(unix)]
    fn ask(&mut self, request: &Request) -> Result<Reply, Unreachable> {
        let mut dialed = match self.dialed.take() {
            Some(dialed) => dialed,
            None => super::dial::Dialed::dial(&self.folder)
                .map_err(|why| Unreachable(why.to_string()))?,
        };
        let reply = dialed
            .ask(request)
            .map_err(|why| Unreachable(why.to_string()))?;
        self.dialed = Some(dialed);
        Ok(reply)
    }

    #[cfg(not(unix))]
    fn ask(&mut self, _: &Request) -> Result<Reply, Unreachable> {
        let folder = self.folder.display();
        Err(Unreachable(format!(
            "this system has no sockets to reach the editor of {folder} by"
        )))
    }
}

/// Serves an agent reading from `input` and writing to `output` until it closes its
/// end, as the specification has a server do.
pub fn serve(
    input: &mut impl BufRead,
    output: &mut impl Write,
    editor: &mut dyn Editor,
) -> io::Result<()> {
    let mut server = Server::new(env!("CARGO_PKG_VERSION"));
    loop {
        let answer = match lines::read(input, mcp::MAX_LINE)? {
            Line::End => return Ok(()),
            Line::TooLong => Some(server.too_long()),
            Line::Whole(line) if line.trim_ascii().is_empty() => None,
            Line::Whole(line) => server.hear(&line, editor),
        };
        if let Some(mut answer) = answer {
            answer.push('\n');
            output.write_all(answer.as_bytes())?;
            output.flush()?;
        }
    }
}
