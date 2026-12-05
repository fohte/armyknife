use std::io::{self, Read, Write};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stream {
    Stdout,
    Stderr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WorkerMessage {
    Started,
    StartFailed(String),
    Chunk { stream: Stream, bytes: Vec<u8> },
    Exited { code: i32, elapsed: Duration },
    HandoffAccepted { command_pid: u32 },
    HandoffRejected(String),
    ForegroundResult { code: i32, output_incomplete: bool },
    ReadError { stream: Stream, message: String },
}

pub(super) fn write_worker_message(
    writer: &mut impl Write,
    message: &WorkerMessage,
) -> io::Result<()> {
    match message {
        WorkerMessage::Started => writer.write_all(&[7])?,
        WorkerMessage::StartFailed(message) => {
            writer.write_all(&[8])?;
            write_bytes(writer, message.as_bytes())?;
        }
        WorkerMessage::Chunk { stream, bytes } => {
            writer.write_all(&[1, stream_tag(*stream)])?;
            write_bytes(writer, bytes)?;
        }
        WorkerMessage::Exited { code, elapsed } => {
            writer.write_all(&[2])?;
            writer.write_all(&code.to_le_bytes())?;
            let elapsed_nanos = elapsed.as_nanos().min(u64::MAX as u128) as u64;
            writer.write_all(&elapsed_nanos.to_le_bytes())?;
        }
        WorkerMessage::HandoffAccepted { command_pid } => {
            writer.write_all(&[3])?;
            writer.write_all(&command_pid.to_le_bytes())?;
        }
        WorkerMessage::HandoffRejected(reason) => {
            writer.write_all(&[4])?;
            write_bytes(writer, reason.as_bytes())?;
        }
        WorkerMessage::ForegroundResult {
            code,
            output_incomplete,
        } => {
            writer.write_all(&[5])?;
            writer.write_all(&code.to_le_bytes())?;
            writer.write_all(&[u8::from(*output_incomplete)])?;
        }
        WorkerMessage::ReadError { stream, message } => {
            writer.write_all(&[6, stream_tag(*stream)])?;
            write_bytes(writer, message.as_bytes())?;
        }
    }
    writer.flush()
}

pub(super) fn read_worker_message(reader: &mut impl Read) -> io::Result<WorkerMessage> {
    let mut tag = [0];
    reader.read_exact(&mut tag)?;
    match tag[0] {
        7 => Ok(WorkerMessage::Started),
        8 => Ok(WorkerMessage::StartFailed(read_text(reader)?)),
        1 => {
            let mut stream = [0];
            reader.read_exact(&mut stream)?;
            Ok(WorkerMessage::Chunk {
                stream: parse_stream(stream[0])?,
                bytes: read_bytes(reader)?,
            })
        }
        2 => {
            let mut code = [0; 4];
            let mut elapsed = [0; 8];
            reader.read_exact(&mut code)?;
            reader.read_exact(&mut elapsed)?;
            Ok(WorkerMessage::Exited {
                code: i32::from_le_bytes(code),
                elapsed: Duration::from_nanos(u64::from_le_bytes(elapsed)),
            })
        }
        3 => {
            let mut pid = [0; 4];
            reader.read_exact(&mut pid)?;
            Ok(WorkerMessage::HandoffAccepted {
                command_pid: u32::from_le_bytes(pid),
            })
        }
        4 => Ok(WorkerMessage::HandoffRejected(read_text(reader)?)),
        5 => {
            let mut code = [0; 4];
            let mut output_incomplete = [0];
            reader.read_exact(&mut code)?;
            reader.read_exact(&mut output_incomplete)?;
            match output_incomplete[0] {
                0 => Ok(WorkerMessage::ForegroundResult {
                    code: i32::from_le_bytes(code),
                    output_incomplete: false,
                }),
                1 => Ok(WorkerMessage::ForegroundResult {
                    code: i32::from_le_bytes(code),
                    output_incomplete: true,
                }),
                _ => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unknown output completeness flag",
                )),
            }
        }
        6 => {
            let mut stream = [0];
            reader.read_exact(&mut stream)?;
            Ok(WorkerMessage::ReadError {
                stream: parse_stream(stream[0])?,
                message: read_text(reader)?,
            })
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unknown background worker message",
        )),
    }
}

fn write_bytes(writer: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    let length = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "message is too large"))?;
    writer.write_all(&length.to_le_bytes())?;
    writer.write_all(bytes)
}

fn read_bytes(reader: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let mut bytes = vec![0; u32::from_le_bytes(length) as usize];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn read_text(reader: &mut impl Read) -> io::Result<String> {
    String::from_utf8(read_bytes(reader)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn stream_tag(stream: Stream) -> u8 {
    match stream {
        Stream::Stdout => 1,
        Stream::Stderr => 2,
    }
}

fn parse_stream(stream: u8) -> io::Result<Stream> {
    match stream {
        1 => Ok(Stream::Stdout),
        2 => Ok(Stream::Stderr),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unknown output stream",
        )),
    }
}
