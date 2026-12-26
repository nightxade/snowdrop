//! Broadway's protocol, as its own browser client speaks it: a web socket carrying binary messages,
//! big-endian towards the server and little-endian back.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;

/// What the server tells a client. Drawing is skipped: journeys ask the app itself what it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    GrabPointer,
    UngrabPointer,
    NewSurface {
        id: u16,
        frame: Frame,
    },
    ShowSurface {
        id: u16,
    },
    HideSurface {
        id: u16,
    },
    DestroySurface {
        id: u16,
    },
    MoveResize {
        id: u16,
        position: Option<(i16, i16)>,
        size: Option<(u16, u16)>,
    },
    Raise {
        id: u16,
    },
    Roundtrip {
        id: u16,
        tag: u32,
    },
    Disconnected,
    Drawing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
}

/// What a client tells the server, by number.
#[derive(Clone, Copy, Debug)]
#[repr(i32)]
pub enum Event {
    Enter = 0,
    Leave = 1,
    PointerMove = 2,
    ButtonPress = 3,
    ButtonRelease = 4,
    Scroll = 6,
    KeyPress = 7,
    KeyRelease = 8,
    GrabNotify = 9,
    UngrabNotify = 10,
    ConfigureNotify = 11,
    ScreenSizeChanged = 12,
    RoundtripNotify = 14,
}

/// Opens the web socket. The key is fixed: this is one local socket, not the web.
pub fn connect(mut stream: UnixStream) -> io::Result<(UnixStream, BufReader<UnixStream>)> {
    stream.write_all(
        b"GET /socket HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
          Origin: http://localhost\r\nSec-WebSocket-Key: c25vd2Ryb3Atam91cm5leQ==\r\n\
          Sec-WebSocket-Protocol: broadway\r\nSec-WebSocket-Version: 13\r\n\r\n",
    )?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if !line.contains(" 101 ") {
        return Err(io::Error::other(format!(
            "the display refused us: {}",
            line.trim()
        )));
    }
    while line.trim_end() != "" {
        line.clear();
        reader.read_line(&mut line)?;
    }
    Ok((stream, reader))
}

pub fn write_event(
    out: &mut impl Write,
    event: Event,
    serial: u32,
    time_ms: u32,
    arguments: &[i32],
) -> io::Result<()> {
    let mut frame = vec![0x82];
    let length = 4 * (3 + arguments.len());
    // No event has more than ten arguments, so the short form always fits. The mask is all zeros.
    frame.push(0x80 | u8::try_from(length).map_err(io::Error::other)?);
    frame.extend([0; 4]);
    frame.extend((event as i32).to_be_bytes());
    frame.extend(serial.to_be_bytes());
    frame.extend(time_ms.to_be_bytes());
    frame.extend(arguments.iter().flat_map(|a| a.to_be_bytes()));
    out.write_all(&frame)
}

/// The next web socket message.
pub fn read_message(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut head = [0; 2];
    input.read_exact(&mut head)?;
    let length = match head[1] & 0x7f {
        126 => {
            let mut long = [0; 2];
            input.read_exact(&mut long)?;
            u64::from(u16::from_be_bytes(long))
        }
        127 => {
            let mut long = [0; 8];
            input.read_exact(&mut long)?;
            u64::from_be_bytes(long)
        }
        short => u64::from(short),
    };
    let mut message = vec![0; usize::try_from(length).map_err(io::Error::other)?];
    input.read_exact(&mut message)?;
    Ok(message)
}

/// Reads the commands in a message, each with the serial it came with.
pub fn parse(message: &[u8]) -> io::Result<Vec<(u32, Command)>> {
    let mut input = Input(message);
    let mut out = Vec::new();
    while !input.0.is_empty() {
        let op = input.u8()?;
        let serial = input.u32()?;
        out.push((serial, input.command(op)?));
    }
    Ok(out)
}

struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn take<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let (head, rest) = self
            .0
            .split_first_chunk()
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        self.0 = rest;
        Ok(*head)
    }

    fn skip(&mut self, bytes: u64) -> io::Result<()> {
        let bytes = usize::try_from(bytes).map_err(io::Error::other)?;
        self.0 = self.0.get(bytes..).ok_or(io::ErrorKind::UnexpectedEof)?;
        Ok(())
    }

    fn u8(&mut self) -> io::Result<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    fn u16(&mut self) -> io::Result<u16> {
        self.take().map(u16::from_le_bytes)
    }

    fn i16(&mut self) -> io::Result<i16> {
        self.take().map(i16::from_le_bytes)
    }

    fn u32(&mut self) -> io::Result<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn command(&mut self, op: u8) -> io::Result<Command> {
        Ok(match op {
            0 => {
                self.skip(3)?;
                Command::GrabPointer
            }
            1 => Command::UngrabPointer,
            2 => Command::NewSurface {
                id: self.u16()?,
                frame: Frame {
                    x: self.i16()?,
                    y: self.i16()?,
                    width: self.u16()?,
                    height: self.u16()?,
                },
            },
            3 => Command::ShowSurface { id: self.u16()? },
            4 => Command::HideSurface { id: self.u16()? },
            5 => Command::Raise { id: self.u16()? },
            7 => Command::DestroySurface { id: self.u16()? },
            8 => {
                let id = self.u16()?;
                let has = self.u8()?;
                let position =
                    (has & 1 != 0).then(|| Ok::<_, io::Error>((self.i16()?, self.i16()?)));
                let position = position.transpose()?;
                let size = (has & 2 != 0).then(|| Ok::<_, io::Error>((self.u16()?, self.u16()?)));
                Command::MoveResize {
                    id,
                    position,
                    size: size.transpose()?,
                }
            }
            10 => Command::Disconnected,
            16 => Command::Roundtrip {
                id: self.u16()?,
                tag: self.u32()?,
            },
            // Lower a surface, set the keyboard; set a parent; release or upload a texture; draw.
            6 | 12 => self.drawing(2)?,
            9 | 14 => self.drawing(4)?,
            13 => {
                self.skip(4)?;
                let bytes = self.u32()?;
                self.drawing(bytes.into())?
            }
            15 => {
                self.skip(2)?;
                let words = self.u32()?;
                self.drawing(u64::from(words) * 4)?
            }
            other => return Err(io::Error::other(format!("unknown display command {other}"))),
        })
    }

    fn drawing(&mut self, bytes: u64) -> io::Result<Command> {
        self.skip(bytes).map(|()| Command::Drawing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_commands_one_after_another() {
        let message = [
            [2, 7, 0, 0, 0, 1, 0, 0xff, 0xff, 5, 0, 0x4c, 4, 0xd0, 2].as_slice(),
            // A drawing of one word, which is skipped.
            &[15, 8, 0, 0, 0, 1, 0, 1, 0, 0, 0, 9, 9, 9, 9],
            &[8, 9, 0, 0, 0, 1, 0, 2, 100, 0, 50, 0],
            &[16, 10, 0, 0, 0, 1, 0, 42, 0, 0, 0],
        ]
        .concat();
        let frame = Frame {
            x: -1,
            y: 5,
            width: 1100,
            height: 720,
        };
        assert_eq!(
            parse(&message).unwrap(),
            [
                (7, Command::NewSurface { id: 1, frame }),
                (8, Command::Drawing),
                (
                    9,
                    Command::MoveResize {
                        id: 1,
                        position: None,
                        size: Some((100, 50))
                    }
                ),
                (10, Command::Roundtrip { id: 1, tag: 42 }),
            ]
        );
    }

    #[test]
    fn a_message_cut_short_is_an_error() {
        assert!(parse(&[3, 0, 0, 0, 0, 1]).is_err());
        assert!(parse(&[13, 0, 0, 0, 0, 1, 0, 0, 0, 200, 0, 0, 0, 1]).is_err());
    }

    #[test]
    fn an_event_is_one_masked_frame() {
        let mut out = Vec::new();
        write_event(&mut out, Event::KeyPress, 3, 4, &[97, 0]).unwrap();
        assert_eq!(out[..6], [0x82, 0x80 | 20, 0, 0, 0, 0]);
        assert_eq!(
            out[6..],
            [0, 0, 0, 7, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0, 97, 0, 0, 0, 0]
        );
    }
}
