use super::*;
use std::io;
pub fn devices() -> Vec<String> {
    let Ok(o) = cmd("ffmpeg.exe")
        .args([
            "-hide_banner",
            "-list_devices",
            "true",
            "-f",
            "dshow",
            "-i",
            "dummy",
        ])
        .output()
    else {
        return vec![];
    };
    parse_devices(&String::from_utf8_lossy(&o.stderr))
}
fn parse_devices(s: &str) -> Vec<String> {
    s.lines()
        .filter(|s| s.trim_end().ends_with("(audio)"))
        .filter_map(|s| Some(s.split('"').nth(1)?.to_string()))
        .collect()
}
pub struct Recorder {
    pub child: Child,
    pub dir: Option<PathBuf>,
    pub start: Instant,
}
impl Recorder {
    pub fn start(replay: bool, mic: &str, folder: &PathBuf) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let mut c = cmd("ffmpeg.exe");
        c.args(
            "-hide_banner -loglevel error -f lavfi -i ddagrab=output_idx=0:framerate=60"
                .split_whitespace(),
        );
        if !mic.is_empty() {
            c.args(["-thread_queue_size", "512", "-f", "dshow", "-i"])
                .arg(format!("audio={mic}"))
                .args([
                    "-c:a",
                    "aac",
                    "-b:a",
                    "160k",
                    "-af",
                    "aresample=async=1:first_pts=0",
                ]);
        }
        c.args("-c:v h264_nvenc -preset p3 -b:v 12M -g 60 -bf 0 -forced-idr 1 -force_key_frames expr:gte(t,n_forced*1)".split_whitespace());
        let mut dir = None;
        if replay {
            let d = std::env::current_dir()?.join(format!("buffer-{}", stamp()));
            fs::create_dir(&d)?;
            c.args("-f segment -segment_time 1 -reset_timestamps 1".split_whitespace())
                .arg(d.join("%010d.ts"));
            dir = Some(d);
        } else {
            c.args(["-movflags", "+frag_keyframe+empty_moov+default_base_moof"])
                .arg(folder.join(format!("Recording-{}.mp4", stamp())));
        }
        let result = c
            .stdin(Stdio::piped())
            .stderr(fs::File::create(if replay {
                "capture.log"
            } else {
                "record.log"
            })?)
            .spawn();
        if result.is_err() {
            if let Some(d) = &dir {
                let _ = fs::remove_dir(d);
            }
        }
        Ok(Self {
            child: result?,
            dir,
            start: Instant::now(),
        })
    }
    pub fn trim(&self, len: usize) -> Vec<PathBuf> {
        let mut files = segments(self.dir.as_ref().unwrap());
        for f in files.drain(..files.len().saturating_sub(len)) {
            let _ = fs::remove_file(f);
        }
        files
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(mut p) = self.child.stdin.take() {
            let _ = p.write_all(b"q\n");
        }
        for _ in 0..100 {
            if let Ok(Some(exit)) = self.child.try_wait() {
                if self.dir.is_none() {
                    status(if exit.success() {
                        "Запись сохранена"
                    } else {
                        "Ошибка записи · record.log"
                    });
                }
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            status("Таймаут остановки записи");
        }
        let _ = self.child.wait();
        if let Some(d) = &self.dir {
            let _ = fs::remove_dir_all(d);
        }
    }
}
#[test]
fn inputs() {
    assert_eq!(
        parse_devices("x \"cam\" (video)\nx \"USB Mic\" (audio)\n"),
        ["USB Mic"]
    );
}

fn segments(dir: &PathBuf) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|x| x.extension().is_some_and(|e| e == "ts"))
        .collect();
    files.sort();
    files.pop();
    files
}
pub fn save(files: &[PathBuf], folder: PathBuf) -> std::io::Result<()> {
    if files.is_empty() {
        status("Буфер пока пуст");
        return Ok(());
    }
    let id = stamp();
    let dir = PathBuf::from(format!("export-{id}"));
    fs::create_dir(&dir)?;
    fs::create_dir_all(&folder)?;
    let mut list = String::new();
    for (i, f) in files.iter().enumerate() {
        let dest = dir.join(format!("{i}.ts"));
        fs::hard_link(f, &dest).or_else(|_| fs::copy(f, dest).map(|_| ()))?;
        list += &format!("file '{i}.ts'\n")
    }
    let path = dir.join("list.txt");
    fs::write(&path, list)?;
    status("Сохранение…");
    thread::spawn(move || {
        let ok = cmd("ffmpeg.exe")
            .args(["-nostdin", "-f", "concat", "-safe", "1", "-i"])
            .arg(path)
            .args(["-c", "copy", "-movflags", "+faststart"])
            .arg(folder.join(format!("Reuz-{id}.mp4")))
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            let _ = fs::remove_dir_all(dir);
            status("Клип сохранён")
        } else {
            status("Ошибка MP4 · файлы в export")
        }
    });
    Ok(())
}

#[test]
fn frame_stats() {
    assert_eq!(stats(&[10.; 100]), "100 FPS     1% LOW  100     10.0 ms")
}
#[test]
fn buffer() {
    let d = std::env::temp_dir().join(format!("test-{}", stamp()));
    fs::create_dir(&d).unwrap();
    for i in [3, 1, 2] {
        fs::write(d.join(format!("{i}.ts")), []).unwrap()
    }
    assert_eq!(segments(&d), [d.join("1.ts"), d.join("2.ts")]);
    fs::remove_dir_all(d).unwrap()
}

pub fn default_input() -> windows::core::Result<String> {
    use windows::Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::*,
        System::Com::{StructuredStorage::*, *},
    };
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eCapture, eMultimedia)?;
        let store = device.OpenPropertyStore(STGM_READ)?;
        let mut value = store.GetValue(&PKEY_Device_FriendlyName)?;
        let text = PropVariantToStringAlloc(&value);
        let _ = PropVariantClear(&mut value);
        let text = text?;
        let name = text.to_string();
        CoTaskMemFree(Some(text.0.cast()));
        Ok(name?)
    }
}
