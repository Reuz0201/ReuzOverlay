#![windows_subsystem = "windows"]
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    mem::zeroed,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    ptr::null_mut,
    sync::Mutex,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        SystemInformation::*,
        Threading::{GetCurrentProcessId, GetSystemTimes},
    },
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
static GPU: Mutex<String> = Mutex::new(String::new());
static FPS: Mutex<Option<(Instant, String)>> = Mutex::new(None);
static STATUS: Mutex<String> = Mutex::new(String::new());
fn status(s: &str) {
    *STATUS.lock().unwrap() = s.into()
}
fn cmd(name: &str) -> Command {
    let mut c = Command::new(name);
    c.creation_flags(0x08000000);
    c
}
fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}
fn ticks(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}
fn cpu() -> (u64, u64) {
    unsafe {
        let (mut i, mut k, mut u) = (zeroed(), zeroed(), zeroed());
        GetSystemTimes(&mut i, &mut k, &mut u);
        (ticks(i), ticks(k) + ticks(u))
    }
}
fn metrics() {
    let mut prev = cpu();
    loop {
        let out = cmd("nvidia-smi")
            .args([
                "--query-gpu=utilization.gpu,temperature.gpu,power.draw,memory.used,clocks.gr",
                "--format=csv,noheader,nounits",
            ])
            .output();
        let s = out
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let v: Vec<_> = s.trim().split(", ").collect();
        let gpu = if v.len() == 5 {
            format!(
                "GPU  {}%    {}°C    {} W    {} MHz\nVRAM   {} MiB",
                v[0],
                v[1],
                v[2].split('.').next().unwrap(),
                v[4],
                v[3]
            )
        } else {
            "GPU   —\nVRAM   —".into()
        };
        let now = cpu();
        let load = 100.
            - 100. * now.0.saturating_sub(prev.0) as f64
                / now.1.saturating_sub(prev.1).max(1) as f64;
        prev = now;
        let mut m: MEMORYSTATUSEX = unsafe { zeroed() };
        m.dwLength = std::mem::size_of_val(&m) as u32;
        unsafe {
            GlobalMemoryStatusEx(&mut m);
        }
        *GPU.lock().unwrap() = format!("{gpu}     CPU  {load:.0}%    RAM  {}%", m.dwMemoryLoad);
        thread::sleep(Duration::from_secs(2))
    }
}
fn stats(a: &[f64]) -> String {
    let mut b = a.to_vec();
    b.sort_by(f64::total_cmp);
    let n = b.len().div_ceil(100);
    format!(
        "{:.0} FPS     1% LOW  {:.0}     {:.1} ms",
        1000. * b.len() as f64 / b.iter().sum::<f64>(),
        1000. * n as f64 / b.iter().rev().take(n).sum::<f64>(),
        a.last().unwrap()
    )
}
fn monitor() -> Option<Child> {
    let mut c = cmd("PresentMon.exe")
        .args(["--output_stdout", "--no_console_stats", "--v1_metrics"])
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let pipe = c.stdout.take()?;
    thread::spawn(move || {
        let mut ix = None;
        let mut frames = std::collections::VecDeque::new();
        let mut last = 0;
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            let cols: Vec<_> = line
                .split(',')
                .map(|x| x.trim().trim_matches('"'))
                .collect();
            if let (Some(i), Some(j)) = (
                cols.iter().position(|&x| x == "ProcessID"),
                cols.iter()
                    .position(|&x| x == "MsBetweenPresents" || x == "FrameTime"),
            ) {
                ix = Some((i, j));
                continue;
            }
            let Some((i, j)) = ix else { continue };
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
                if pid == GetCurrentProcessId() {
                    continue;
                }
            }
            if cols.get(i).and_then(|v| v.parse().ok()) != Some(pid) {
                continue;
            }
            if last != pid {
                frames.clear();
                last = pid
            }
            if let Some(dt) = cols
                .get(j)
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|x| *x > 0. && x.is_finite())
            {
                frames.push_back(dt);
                if frames.len() > 600 {
                    frames.pop_front();
                }
                if frames.len() >= 10
                    && FPS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_none_or(|x| x.0.elapsed().as_millis() > 250)
                {
                    *FPS.lock().unwrap() = Some((Instant::now(), stats(frames.make_contiguous())))
                }
            }
        }
    });
    Some(c)
}

mod capture;
mod ui;
mod update;
use capture::Recorder;
use serde_json::{json, Value};

fn length(n: u64) -> usize {
    n.clamp(5, 300) as usize
}
#[test]
fn limits() {
    assert_eq!([0, 5, 72, 300, 999].map(length), [5, 5, 72, 300, 300]);
}
fn main() {
    unsafe {
        std::env::set_current_dir(std::env::current_exe().unwrap().parent().unwrap()).unwrap();
        let check = std::env::args().any(|a| a == "--check");
        let (h, hud, web, rx) = ui::create();
        let mut cfg: Value = fs::read("overlay.json")
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .filter(Value::is_object)
            .unwrap_or(json!({}));
        let mut len = length(cfg["len"].as_u64().unwrap_or(30));
        let mut folder = PathBuf::from(cfg["folder"].as_str().unwrap_or("Clips"));
        let mut mic = cfg["mic"].as_str().unwrap_or("@default").to_string();
        let mut inputs = capture::devices();
        let mut default_name = capture::default_input().unwrap_or_default();

        let mut unavailable = vec![];
        for (i, key, name) in [
            (1, 90, "Alt+Z"),
            (2, 117, "Alt+F6"),
            (3, 119, "Alt+F8"),
            (4, 120, "Alt+F9"),
            (5, 121, "Alt+F10"),
            (6, 82, "Alt+R"),
        ] {
            if RegisterHotKey(h, i, MOD_ALT | MOD_NOREPEAT, key) == 0 {
                unavailable.push(name);
            }
        }
        let mut replay: Option<Recorder> = None;
        let mut manual: Option<Recorder> = None;
        let mut visible = true;
        let mut stats_on = cfg["hud"].as_bool().unwrap_or(false);
        let mut pm = None;
        if !check {
            thread::spawn(update::check);
            thread::spawn(metrics);
            pm = monitor();
            ShowWindow(h, SW_SHOW);
            SetForegroundWindow(h);
        }
        let mut msg: MSG = zeroed();
        let mut ready = false;
        let mut last = Instant::now() - Duration::from_secs(2);
        let started = Instant::now();
        let mut secs = 0;
        SetTimer(h, 1, 80, None);
        'events: while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            let hot = msg.message == WM_HOTKEY;
            if !hot && !(msg.message == WM_TIMER && msg.hwnd == h) {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                continue;
            }
            let mut actions: Vec<_> = rx.try_iter().collect();
            if hot {
                actions.push(
                    ["", "toggle", "toggle", "replay", "record", "save", "hud"][msg.wParam].into(),
                );
            }
            let changed = !actions.is_empty();
            for a in actions {
                match a.as_str() {
                    "ready" => ready = true,
                    "quit" => break 'events,
                    "toggle" | "close" => {
                        visible = !visible && a == "toggle";
                        if visible {
                            ShowWindow(h, SW_SHOW);
                            SetForegroundWindow(h);
                            let _ = web.focus();
                        } else {
                            ShowWindow(h, SW_HIDE);
                        }
                    }
                    "hud" => stats_on = !stats_on,
                    "refresh" => {
                        default_name = capture::default_input().unwrap_or_default();
                        inputs = capture::devices();
                    }
                    "folder" => {
                        if fs::create_dir_all(&folder).is_ok() {
                            let _ = cmd("explorer.exe").arg(&folder).spawn();
                        }
                    }
                    "record" | "replay" => {
                        let is_rep = a == "replay";
                        let slot = if is_rep { &mut replay } else { &mut manual };
                        if let Some(old) = slot.take() {
                            drop(old);
                            if is_rep {
                                status("Повтор выключен");
                            }
                        } else {
                            let source = if mic == "@default" {
                                match capture::default_input() {
                                    Ok(name) => name,
                                    Err(_) => {
                                        status("Нет системного микрофона · выберите вход");
                                        continue;
                                    }
                                }
                            } else {
                                mic.clone()
                            };
                            match Recorder::start(is_rep, &source, &folder) {
                                Ok(rec) => {
                                    *slot = Some(rec);
                                    status(if is_rep {
                                        "Буфер запущен"
                                    } else {
                                        "Запись началась"
                                    });
                                }
                                Err(e) => status(&format!("Проверьте FFmpeg и папку · {e}")),
                            }
                        }
                    }
                    "save" => {
                        if let Some(r) = &replay {
                            if capture::save(&r.trim(len), folder.clone()).is_err() {
                                status("Ошибка сохранения клипа");
                            }
                        } else {
                            status("Сначала включите повтор")
                        }
                    }
                    _ => {
                        if let Some(n) = a.strip_prefix("len:").and_then(|s| s.parse().ok()) {
                            len = length(n);
                        }
                        if let Some(s) = a.strip_prefix("mic:") {
                            if s == "@default" || s.is_empty() || inputs.iter().any(|x| x == s) {
                                mic = s.into();
                                status("Для следующего запуска записи и повтора");
                            }
                        }
                        if let Some(s) = a.strip_prefix("path:") {
                            let p = PathBuf::from(s.trim());
                            if (p.is_absolute() || s == "Clips") && fs::create_dir_all(&p).is_ok() {
                                folder = p;
                                status("Папка сохранена");
                            } else {
                                status("Нужен доступный полный путь");
                            }
                        }
                    }
                }
                if !check && !matches!(a.as_str(), "ready" | "toggle" | "close" | "folder" | "save")
                {
                    cfg = json!({"mic":mic,"len":len,"folder":folder,"hud":stats_on});
                    if fs::write("overlay.json", cfg.to_string()).is_err() {
                        status("Настройки не сохранены");
                    }
                }
            }
            if check && started.elapsed().as_secs() > 12 {
                std::process::exit(2);
            }
            if !changed && last.elapsed().as_millis() < 450 {
                continue;
            }
            last = Instant::now();
            for (slot, err) in [
                (&mut replay, "Ошибка повтора · capture.log"),
                (&mut manual, "Ошибка записи · record.log"),
            ] {
                if slot
                    .as_mut()
                    .is_some_and(|r| matches!(r.child.try_wait(), Ok(Some(_))))
                {
                    *slot = None;
                    status(err);
                }
            }
            if replay.is_some() || secs > 0 {
                secs = replay.as_ref().map_or(0, |r| r.trim(len).len());
            }
            let elapsed = manual.as_ref().map(|r| r.start.elapsed().as_secs());
            let fps = FPS
                .lock()
                .unwrap()
                .as_ref()
                .filter(|x| x.0.elapsed().as_secs() < 2)
                .map(|x| x.1.clone())
                .unwrap_or("FPS   —".into());
            let summary = format!(
                "{}     {}     {}\n{}\n{}\n{}",
                elapsed.map_or("REUZ".into(), |s| format!(
                    "REC {:02}:{:02}",
                    s / 60,
                    s % 60
                )),
                if replay.is_some() {
                    format!("REPLAY  {secs}/{len} s")
                } else {
                    String::new()
                },
                if mic.is_empty() { "" } else { "MIC" },
                fps,
                *GPU.lock().unwrap(),
                *STATUS.lock().unwrap()
            );
            if stats_on && !check {
                ShowWindow(hud, SW_SHOWNOACTIVATE);
                ui::paint(hud, &summary);
            } else {
                ShowWindow(hud, SW_HIDE);
            }
            if visible && ready {
                let state = json!({"replay":replay.is_some(),"secs":secs,"len":len,"elapsed":elapsed,"mic":mic,"defaultName":default_name,"inputs":inputs,"folder":folder,"hud":stats_on,"fps":fps,"status":*STATUS.lock().unwrap(),"keys":unavailable,"version":env!("CARGO_PKG_VERSION"),"update":*update::INFO.lock().unwrap()});
                let _ = web.evaluate_script(&format!("render({state})"));
            }
            if check && ready {
                ui::paint(hud, &summary);
                break;
            }
        }
        drop(manual);
        drop(replay);
        if let Some(c) = &mut pm {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
