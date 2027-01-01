//! Windows console input, output and lifetime of the --console-host process.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::encoding::{Utf8StreamDecoder, Utf16Input};
use super::parse_host_args;
use super::protocol::{
    FrameDecoder, MAX_CHUNK_LEN, ParentMessage, decode_parent_frame, encode_hello, encode_input,
    encode_resize,
};

type Handle = *mut c_void;

const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const INVALID_HANDLE_VALUE: isize = -1;

const ENABLE_PROCESSED_OUTPUT: u32 = 0x0001;
const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
const ENABLE_WINDOW_INPUT: u32 = 0x0008;
const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;
const ENABLE_VIRTUAL_TERMINAL_INPUT: u32 = 0x0200;

const KEY_EVENT: u16 = 0x0001;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT_MS: u32 = 200;

const HOST_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

static CLOSING: AtomicBool = AtomicBool::new(false);

#[repr(C)]
#[derive(Clone, Copy)]
struct Coord {
    x: i16,
    y: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SmallRect {
    left: i16,
    top: i16,
    right: i16,
    bottom: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct ConsoleScreenBufferInfo {
    size: Coord,
    cursor: Coord,
    attributes: u16,
    window: SmallRect,
    max_window: Coord,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KeyEventRecord {
    key_down: i32,
    repeat_count: u16,
    virtual_key_code: u16,
    virtual_scan_code: u16,
    unicode_char: u16,
    control_key_state: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
union EventUnion {
    key: KeyEventRecord,
    align: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputRecord {
    event_type: u16,
    pad: u16,
    event: EventUnion,
}

const _: () = assert!(std::mem::size_of::<InputRecord>() == 20);
const _: () = assert!(std::mem::size_of::<ConsoleScreenBufferInfo>() == 22);

type CtrlHandler = Option<unsafe extern "system" fn(u32) -> i32>;

#[allow(dead_code)]
unsafe extern "system" {
    fn GetConsoleWindow() -> Handle;
    fn AttachConsole(process_id: u32) -> i32;
    fn AllocConsole() -> i32;
    fn SetConsoleTitleW(title: *const u16) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security_attributes: *mut c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> Handle;
    fn SetConsoleMode(handle: Handle, mode: u32) -> i32;
    fn GetConsoleScreenBufferInfo(handle: Handle, info: *mut ConsoleScreenBufferInfo) -> i32;
    fn ReadConsoleInputW(
        handle: Handle,
        records: *mut InputRecord,
        len: u32,
        read: *mut u32,
    ) -> i32;
    fn WaitForSingleObject(handle: Handle, millis: u32) -> u32;
    fn WriteConsoleW(
        handle: Handle,
        buffer: *const u16,
        len: u32,
        written: *mut u32,
        reserved: *mut c_void,
    ) -> i32;
    fn SetConsoleCtrlHandler(handler: CtrlHandler, add: i32) -> i32;
}

unsafe extern "system" fn ctrl_handler(ctrl_type: u32) -> i32 {
    match ctrl_type {
        // CTRL_C_EVENT / CTRL_BREAK_EVENT: ignored here; Ctrl+C arrives as
        // an input byte (0x03) and is forwarded to the remote PTY.
        0 | 1 => 1,
        _ => 0,
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wait_forever() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn zero_record() -> InputRecord {
    InputRecord {
        event_type: 0,
        pad: 0,
        event: EventUnion { align: [0; 4] },
    }
}

fn write_console(handle: Handle, text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut offset = 0usize;
    while offset < units.len() {
        let mut written = 0u32;
        let ok = unsafe {
            WriteConsoleW(
                handle,
                units[offset..].as_ptr(),
                (units.len() - offset) as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || written == 0 {
            return false;
        }
        offset += written as usize;
    }
    true
}

fn query_size(output: Handle) -> Option<(u16, u16)> {
    let mut info: ConsoleScreenBufferInfo = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetConsoleScreenBufferInfo(output, &mut info) };
    if ok == 0 {
        return None;
    }
    let cols = i32::from(info.window.right) - i32::from(info.window.left) + 1;
    let rows = i32::from(info.window.bottom) - i32::from(info.window.top) + 1;
    if cols <= 0 || rows <= 0 {
        return None;
    }
    Some((
        cols.min(i32::from(u16::MAX)) as u16,
        rows.min(i32::from(u16::MAX)) as u16,
    ))
}

fn open_console_device(name: &str, access: u32) -> Option<Handle> {
    let wide_name = wide(name);
    let handle = unsafe {
        CreateFileW(
            wide_name.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle.is_null() || handle as isize == INVALID_HANDLE_VALUE {
        None
    } else {
        Some(handle)
    }
}

fn connect_pipe(path: &str, write: bool) -> Result<File, ()> {
    let deadline = Instant::now() + HOST_CONNECT_TIMEOUT;
    loop {
        let mut options = OpenOptions::new();
        if write {
            options.write(true);
        } else {
            options.read(true);
        }
        match options.open(path) {
            Ok(file) => return Ok(file),
            Err(_) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => return Err(()),
        }
    }
}

fn write_frame(writer: &mut impl Write, frame: &[u8]) -> std::io::Result<()> {
    writer.write_all(frame)?;
    writer.flush()
}

fn send_input(writer: &mut File, bytes: &[u8]) -> bool {
    for chunk in bytes.chunks(MAX_CHUNK_LEN) {
        if write_frame(writer, &encode_input(chunk)).is_err() {
            return false;
        }
    }
    true
}

struct ConsoleHandles {
    input: Handle,
    output: Handle,
}

impl ConsoleHandles {
    fn open() -> Option<Self> {
        let input = open_console_device("CONIN$", GENERIC_READ | GENERIC_WRITE)?;
        let output = open_console_device("CONOUT$", GENERIC_READ | GENERIC_WRITE)?;
        let out_mode = ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
        if unsafe { SetConsoleMode(output, out_mode) } == 0 {
            let _ = write_console(
                output,
                "\r\nRFM: 当前控制台不支持 VT 输出，无法启动远程终端。\r\n",
            );
            return None;
        }
        let in_mode = ENABLE_EXTENDED_FLAGS | ENABLE_VIRTUAL_TERMINAL_INPUT | ENABLE_WINDOW_INPUT;
        if unsafe { SetConsoleMode(input, in_mode) } == 0 {
            let _ = write_console(
                output,
                "\r\nRFM: 当前控制台不支持 VT 输入，无法启动远程终端。\r\n",
            );
            return None;
        }
        unsafe { SetConsoleCtrlHandler(Some(ctrl_handler), 1) };
        Some(Self { input, output })
    }
}

pub(super) fn run(args: &[String]) -> i32 {
    let Ok(parsed) = parse_host_args(args) else {
        return 2;
    };
    unsafe {
        if GetConsoleWindow().is_null()
            && AttachConsole(ATTACH_PARENT_PROCESS) == 0
            && AllocConsole() == 0
        {
            return 1;
        }
    }
    let Some(console) = ConsoleHandles::open() else {
        return 1;
    };
    let to_parent_path = format!("{}-in", parsed.pipe);
    let from_parent_path = format!("{}-out", parsed.pipe);
    let Ok(mut to_parent) = connect_pipe(&to_parent_path, true) else {
        return 1;
    };
    let Ok(from_parent) = connect_pipe(&from_parent_path, false) else {
        return 1;
    };
    if write_frame(&mut to_parent, &encode_hello(&parsed.token)).is_err() {
        return 1;
    }
    let out_handle = console.output as usize;
    let spawned = std::thread::Builder::new()
        .name("rfm-console-out".to_string())
        .spawn(move || output_loop(from_parent, out_handle as Handle));
    if spawned.is_err() {
        return 1;
    }
    input_loop(&console, &mut to_parent)
}

fn output_loop(mut reader: File, output: Handle) {
    let mut decoder = FrameDecoder::new();
    let mut utf8 = Utf8StreamDecoder::new();
    let mut buffer = [0u8; 4096];
    let mut text = String::new();
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) | Err(_) => {
                if CLOSING.load(Ordering::SeqCst) {
                    wait_forever();
                }
                std::process::exit(0);
            }
            Ok(read) => read,
        };
        decoder.push(&buffer[..read]);
        loop {
            let frame = match decoder.next_frame() {
                Ok(Some(frame)) => frame,
                Ok(None) => break,
                Err(_) => std::process::exit(1),
            };
            match decode_parent_frame(frame.tag, &frame.payload) {
                Ok(ParentMessage::Title(title)) => {
                    if !title.is_empty() {
                        let units = wide(&title);
                        unsafe { SetConsoleTitleW(units.as_ptr()) };
                    }
                }
                Ok(ParentMessage::Output(bytes)) => {
                    text.clear();
                    utf8.push(&bytes, &mut text);
                    if !text.is_empty() && !write_console(output, &text) {
                        std::process::exit(0);
                    }
                }
                Ok(ParentMessage::Fatal(message)) => {
                    let notice = format!("\r\n{message}\r\n按任意键关闭窗口\r\n");
                    let _ = write_console(output, &notice);
                    CLOSING.store(true, Ordering::SeqCst);
                    wait_forever();
                }
                Err(_) => std::process::exit(1),
            }
        }
    }
}

fn is_closing_key(virtual_key_code: u16) -> bool {
    // Ignore bare modifier / toggle keys: they should not close the window.
    !matches!(
        virtual_key_code,
        0x10 | 0x11 | 0x12 | 0x14 | 0x5B | 0x5C | 0x90 | 0x91
    )
}

fn input_loop(console: &ConsoleHandles, to_parent: &mut File) -> i32 {
    let mut utf16 = Utf16Input::new();
    let mut last_size = query_size(console.output);
    if let Some((cols, rows)) = last_size
        && write_frame(to_parent, &encode_resize(cols, rows)).is_err()
    {
        return 0;
    }
    let mut records = [zero_record(); 64];
    loop {
        let waited = unsafe { WaitForSingleObject(console.input, WAIT_TIMEOUT_MS) };
        if waited == WAIT_OBJECT_0 {
            let mut read = 0u32;
            let ok = unsafe {
                ReadConsoleInputW(
                    console.input,
                    records.as_mut_ptr(),
                    records.len() as u32,
                    &mut read,
                )
            };
            if ok == 0 {
                return 0;
            }
            let mut text = String::new();
            for record in &records[..read as usize] {
                if record.event_type != KEY_EVENT {
                    continue;
                }
                let key = unsafe { record.event.key };
                if key.key_down == 0 {
                    continue;
                }
                if CLOSING.load(Ordering::SeqCst) {
                    if is_closing_key(key.virtual_key_code) {
                        std::process::exit(0);
                    }
                    continue;
                }
                if key.unicode_char == 0 {
                    continue;
                }
                let repeats = key.repeat_count.clamp(1, 64) as usize;
                for _ in 0..repeats {
                    utf16.push_unit(key.unicode_char, &mut text);
                }
            }
            if !text.is_empty() && !send_input(to_parent, text.as_bytes()) {
                if CLOSING.load(Ordering::SeqCst) {
                    wait_forever();
                }
                return 0;
            }
        }
        if !CLOSING.load(Ordering::SeqCst)
            && let Some(size) = query_size(console.output)
            && Some(size) != last_size
        {
            last_size = Some(size);
            if write_frame(to_parent, &encode_resize(size.0, size.1)).is_err() {
                return 0;
            }
        }
    }
}
