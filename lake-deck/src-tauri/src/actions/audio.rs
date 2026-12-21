use rodio::{Decoder, OutputStream, Sink};
use std::fs::File;
use std::io::BufReader;
use std::sync::mpsc::{self, Sender};
use std::thread;

pub enum AudioCommand {
    Play { path: String, volume: f32 },
    StopAll,
}

/// Dedicated thread owning rodio::OutputStream because CoreAudio OutputStream is !Send on macOS.
#[derive(Clone)]
pub struct AudioWorker {
    tx: Sender<AudioCommand>,
}

impl AudioWorker {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel::<AudioCommand>();
        thread::Builder::new()
            .name("lake-audio-worker".to_string())
            .spawn(move || {
                // Lazy-init audio device on first Play so idle startups & parallel Windows tests never race WASAPI/COM
                let mut stream_opt: Option<(OutputStream, rodio::OutputStreamHandle)> = None;
                let mut sinks: Vec<Sink> = Vec::new();
                while let Ok(cmd) = rx.recv() {
                    // Clean finished sinks
                    sinks.retain(|s| !s.empty());
                    match cmd {
                        AudioCommand::StopAll => {
                            for s in sinks.drain(..) {
                                s.stop();
                            }
                        }
                        AudioCommand::Play { path, volume } => {
                            if stream_opt.is_none() {
                                stream_opt = OutputStream::try_default().ok();
                            }
                            let Some((_, ref handle)) = stream_opt else {
                                tracing::warn!("No audio output device available");
                                continue;
                            };
                            let Ok(file) = File::open(&path) else {
                                tracing::warn!("Soundboard file not found: {path}");
                                continue;
                            };
                            let Ok(source) = Decoder::new(BufReader::new(file)) else {
                                tracing::warn!("Unsupported audio format: {path}");
                                continue;
                            };
                            if let Ok(sink) = Sink::try_new(handle) {
                                sink.set_volume(volume.clamp(0.0, 2.0));
                                sink.append(source);
                                sinks.push(sink);
                            }
                        }
                    }
                }
            })
            .expect("spawn audio worker");
        Self { tx }
    }

    pub fn play(&self, path: String, volume: f32) {
        let _ = self.tx.send(AudioCommand::Play { path, volume });
    }

    pub fn stop_all(&self) {
        let _ = self.tx.send(AudioCommand::StopAll);
    }
}
