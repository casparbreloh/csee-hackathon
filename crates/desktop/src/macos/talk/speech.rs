use super::{
    super::{Result, ui::tick},
    focus,
};
use block2::RcBlock;
use carry_desktop::{
    speech::{By, Choice, ENGINE_SETTING, Hex, choose, recognize, status},
    talk::Speech,
};
use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_avf_audio::{
    AVAudioApplication, AVAudioApplicationRecordPermission, AVAudioRecorder, AVFormatIDKey,
    AVNumberOfChannelsKey, AVSampleRateKey,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSError, NSLocale, NSNumber, NSString, NSURL, NSUserDefaults,
};
use objc2_speech::{
    SFSpeechRecognitionResult, SFSpeechRecognizer, SFSpeechRecognizerAuthorizationStatus,
    SFSpeechURLRecognitionRequest,
};
use std::{
    env,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

type Answer = Arc<Mutex<Option<std::result::Result<Option<String>, String>>>>;

const LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
const NO_SPEECH: [isize; 2] = [1110, 203];
const RECOGNIZE: Duration = Duration::from_secs(10);
const ASK: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(in crate::macos) struct Offline(pub(in crate::macos) String);

impl std::fmt::Display for Offline {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "On-device speech is not available for {}",
            self.0
        )
    }
}

impl std::error::Error for Offline {}

pub(in crate::macos) enum Grant {
    Granted,
    Missing,
    NotAsked,
}

pub(in crate::macos) fn recognition() -> Grant {
    match unsafe { SFSpeechRecognizer::authorizationStatus() } {
        SFSpeechRecognizerAuthorizationStatus::Authorized => Grant::Granted,
        SFSpeechRecognizerAuthorizationStatus::NotDetermined => Grant::NotAsked,
        _ => Grant::Missing,
    }
}

pub(in crate::macos) fn microphone() -> Grant {
    match unsafe { AVAudioApplication::sharedInstance().recordPermission() } {
        AVAudioApplicationRecordPermission::Granted => Grant::Granted,
        AVAudioApplicationRecordPermission::Undetermined => Grant::NotAsked,
        _ => Grant::Missing,
    }
}

fn choice() -> Choice {
    let stored = NSUserDefaults::standardUserDefaults()
        .stringForKey(&NSString::from_str(ENGINE_SETTING))
        .map(|value| value.to_string());
    Choice::setting(stored.as_deref())
}

pub(in crate::macos) fn engine() -> String {
    let choice = choice();
    status(choice, choose(choice, Hex::locate).as_ref())
}

pub(in crate::macos) fn hear(file: &Path) -> Result<()> {
    let mut apple = Apple::new();
    apple.file = Some(file.to_owned());
    println!("Talk engine: {}", apple.engine());
    apple.start()?;
    match apple.finish()? {
        Some(text) if !text.trim().is_empty() => println!("Heard: {}", text.trim()),
        _ => println!("Talk: nothing heard"),
    }
    Ok(())
}

pub(in crate::macos) enum Engine {
    Apple(Apple),
    Transcript(PathBuf),
}

impl Engine {
    pub(in crate::macos) fn new() -> Self {
        match env::var_os("CARRY_SPEECH_TRANSCRIPT") {
            Some(path) => Self::Transcript(PathBuf::from(path)),
            None => Self::Apple(Apple::new()),
        }
    }

    pub(in crate::macos) fn name(&self) -> String {
        match self {
            Self::Apple(apple) => apple.engine(),
            Self::Transcript(_) => "transcript file, no recognizer".into(),
        }
    }
}

impl Speech for Engine {
    type Error = Box<dyn std::error::Error>;

    fn start(&mut self) -> Result<()> {
        match self {
            Self::Apple(apple) => apple.start(),
            Self::Transcript(_) => Ok(()),
        }
    }

    fn finish(&mut self) -> Result<Option<String>> {
        match self {
            Self::Apple(apple) => apple.finish(),
            Self::Transcript(path) => Ok(Some(std::fs::read_to_string(path)?)),
        }
    }

    fn cancel(&mut self) {
        if let Self::Apple(apple) = self {
            apple.cancel();
        }
    }
}

pub(in crate::macos) struct Apple {
    choice: Choice,
    hex: Option<Hex>,
    hints: Vec<String>,
    locale: String,
    file: Option<PathBuf>,
    recorder: Option<Retained<AVAudioRecorder>>,
    recording: PathBuf,
}

impl Apple {
    fn new() -> Self {
        let locale = env::var("CARRY_SPEECH_LOCALE")
            .ok()
            .filter(|locale| !locale.trim().is_empty())
            .unwrap_or_else(|| "en-US".into());
        let choice = choice();
        Self {
            choice,
            hex: choose(choice, Hex::locate),
            hints: Vec::new(),
            locale,
            file: env::var_os("CARRY_SPEECH_FILE").map(PathBuf::from),
            recorder: None,
            recording: env::temp_dir().join(format!("carry-talk-{}.wav", std::process::id())),
        }
    }

    fn engine(&self) -> String {
        let source = match &self.file {
            Some(_) => "file",
            None => "microphone",
        };
        format!(
            "{} · {} · {source}",
            status(self.choice, self.hex.as_ref()),
            self.locale
        )
    }

    fn record(&mut self) -> Result<()> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&self.recording.to_string_lossy()));
        let keys = unsafe {
            [
                AVFormatIDKey.ok_or("AVFAudio is missing")?,
                AVSampleRateKey.ok_or("AVFAudio is missing")?,
                AVNumberOfChannelsKey.ok_or("AVFAudio is missing")?,
            ]
        };
        let values: [Retained<AnyObject>; 3] = [
            NSNumber::numberWithUnsignedInt(LINEAR_PCM).into(),
            NSNumber::numberWithDouble(16_000.).into(),
            NSNumber::numberWithInt(1).into(),
        ];
        let values = values.iter().map(|value| &**value).collect::<Vec<_>>();
        let settings = NSDictionary::from_slices(&keys, &values);
        let recorder = unsafe {
            AVAudioRecorder::initWithURL_settings_error(AVAudioRecorder::alloc(), &url, &settings)
        }
        .map_err(|error| {
            format!(
                "Could not open the microphone: {}",
                error.localizedDescription()
            )
        })?;
        if !unsafe { recorder.record() } {
            return Err("Allow Microphone for Carry to talk to it".into());
        }
        self.recorder = Some(recorder);
        Ok(())
    }

    fn authorized(&self) -> Result<()> {
        if matches!(recognition(), Grant::NotAsked) {
            let answer = Arc::new(Mutex::new(None));
            let slot = Arc::clone(&answer);
            let handler = RcBlock::new(move |status: SFSpeechRecognizerAuthorizationStatus| {
                *slot.lock().unwrap() = Some(status);
            });
            println!("Talk: asking for Speech Recognition");
            unsafe { SFSpeechRecognizer::requestAuthorization(&handler) };
            let start = Instant::now();
            while answer.lock().unwrap().is_none() && start.elapsed() < ASK {
                tick(0.05);
            }
        }
        match recognition() {
            Grant::Granted => Ok(()),
            _ => Err("Allow Speech Recognition for Carry to talk to it".into()),
        }
    }

    fn recognize(&self, path: &Path) -> Result<Option<String>> {
        self.authorized()?;
        let locale = NSLocale::initWithLocaleIdentifier(
            NSLocale::alloc(),
            &NSString::from_str(&self.locale),
        );
        let recognizer =
            unsafe { SFSpeechRecognizer::initWithLocale(SFSpeechRecognizer::alloc(), &locale) }
                .ok_or_else(|| format!("No speech recognizer for {}", self.locale))?;
        if !unsafe { recognizer.supportsOnDeviceRecognition() } {
            return Err(Box::new(Offline(self.locale.clone())));
        }
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let request = unsafe {
            SFSpeechURLRecognitionRequest::initWithURL(SFSpeechURLRecognitionRequest::alloc(), &url)
        };
        let hints = self
            .hints
            .iter()
            .map(|hint| NSString::from_str(hint))
            .collect::<Vec<_>>();
        unsafe {
            request.setRequiresOnDeviceRecognition(true);
            request.setShouldReportPartialResults(false);
            request.setContextualStrings(&NSArray::from_retained_slice(&hints));
        }
        let answer: Answer = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&answer);
        let handler = RcBlock::new(
            move |result: *mut SFSpeechRecognitionResult, error: *mut NSError| {
                let mut slot = slot.lock().unwrap();
                if slot.is_some() {
                    return;
                }
                if let Some(error) = unsafe { error.as_ref() } {
                    *slot = Some(if NO_SPEECH.contains(&error.code()) {
                        Ok(None)
                    } else {
                        Err(error.localizedDescription().to_string())
                    });
                } else if let Some(result) = unsafe { result.as_ref() }
                    && unsafe { result.isFinal() }
                {
                    let text = unsafe { result.bestTranscription().formattedString() };
                    *slot = Some(Ok(Some(text.to_string())));
                }
            },
        );
        let task =
            unsafe { recognizer.recognitionTaskWithRequest_resultHandler(&request, &handler) };
        let start = Instant::now();
        loop {
            if let Some(answer) = answer.lock().unwrap().take() {
                return answer.map_err(|reason| format!("Speech failed: {reason}").into());
            }
            if start.elapsed() >= RECOGNIZE {
                unsafe { task.cancel() };
                return Err("Speech took too long".into());
            }
            tick(0.01);
        }
    }
}

impl Speech for Apple {
    type Error = Box<dyn std::error::Error>;

    fn start(&mut self) -> Result<()> {
        if self.file.is_none() {
            self.record()?;
        }
        self.hints = focus::hints().unwrap_or_default();
        println!("Talk: {} hints", self.hints.len());
        Ok(())
    }

    fn finish(&mut self) -> Result<Option<String>> {
        let path = match &self.file {
            Some(file) => file.clone(),
            None => {
                let recorder = self.recorder.take().ok_or("Carry was not listening")?;
                unsafe { recorder.stop() };
                self.recording.clone()
            }
        };
        let heard = recognize(
            self.hex.as_ref(),
            &path,
            || tick(0.01),
            |path, miss| {
                if let Some(miss) = miss {
                    println!("Talk: {miss} · Apple on-device answers");
                }
                self.recognize(path)
            },
        )
        .map(|heard| {
            if heard.by == By::Hex {
                println!("Talk: heard by Hex");
            }
            heard.text
        });
        if self.file.is_none() {
            let _ = std::fs::remove_file(&self.recording);
        }
        heard
    }

    fn cancel(&mut self) {
        if let Some(recorder) = self.recorder.take() {
            unsafe { recorder.stop() };
            let _ = std::fs::remove_file(&self.recording);
        }
    }
}
