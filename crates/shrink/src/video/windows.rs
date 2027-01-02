//! With Media Foundation, which comes with Windows and uses the graphics card.

use super::{About, Plan, SOUND};
use crate::{Control, Failure};
use std::{path::Path, thread, time::Duration};
use windows::{
    Media::{
        MediaProperties::{MediaEncodingProfile, VideoEncodingQuality},
        Transcoding::{MediaTranscoder, TranscodeFailureReason},
    },
    Storage::{FileProperties::VideoOrientation, StorageFile},
    core::{Error, HSTRING},
};
use windows_future::{AsyncActionProgressHandler, AsyncStatus};

fn broken(e: Error) -> Failure {
    Failure::Broken(e.to_string())
}

/// The editions of Windows without it say so when they are asked.
pub fn is_available() -> bool {
    MediaTranscoder::new().is_ok()
}

fn open(path: &Path) -> Result<StorageFile, Failure> {
    // It wants the whole path, in the way of Windows alone.
    let path = std::path::absolute(path)?;
    let name = HSTRING::from(path.to_string_lossy().trim_start_matches(r"\\?\").replace('/', r"\"));
    StorageFile::GetFileFromPathAsync(&name).and_then(|file| file.join()).map_err(broken)
}

pub fn about(path: &Path) -> Result<About, Failure> {
    let read = || -> windows::core::Result<About> {
        let file = open(path).map_err(|e| Error::new(windows::core::HRESULT(-1), e.to_string()))?;
        let video = file.Properties()?.GetVideoPropertiesAsync()?.join()?;
        // In tenths of a microsecond.
        let seconds = video.Duration()?.Duration as f64 / 1e7;
        let turned = matches!(video.Orientation()?, VideoOrientation::Rotate90 | VideoOrientation::Rotate270);
        let size = (video.Width()?, video.Height()?);
        Ok(About { seconds, size: if turned { (size.1, size.0) } else { size } })
    };
    let about = read().map_err(|e| {
        tracing::debug!("a video to be made lighter: {e}");
        Failure::Unreadable
    })?;
    if about.seconds > 0.0 && about.size.0 > 0 && about.size.1 > 0 { Ok(about) } else { Err(Failure::Unreadable) }
}

pub fn encode(path: &Path, to: &Path, _: &About, plan: &Plan, control: &Control) -> Result<(), Failure> {
    let (source, destination) = (open(path)?, open(to)?);
    let prepared = || {
        let profile = MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD720p)?;
        let video = profile.Video()?;
        video.SetWidth(plan.size.0)?;
        video.SetHeight(plan.size.1)?;
        video.SetBitrate(plan.bitrate)?;
        profile.Audio()?.SetBitrate(SOUND)?;
        let transcoder = MediaTranscoder::new()?;
        transcoder.SetHardwareAccelerationEnabled(true)?;
        // Otherwise it may only copy what is in the right format already.
        transcoder.SetAlwaysReencode(true)?;
        transcoder.PrepareFileTranscodeAsync(&source, &destination, &profile)?.join()
    };
    let prepared = prepared().map_err(broken)?;
    if !prepared.CanTranscode().map_err(broken)? {
        return Err(match prepared.FailureReason().map_err(broken)? {
            TranscodeFailureReason::CodecNotFound => Failure::NoTool,
            TranscodeFailureReason::InvalidProfile => Failure::Broken("this size is refused".into()),
            _ => Failure::Unreadable,
        });
    }
    let work = prepared.TranscodeAsync().map_err(broken)?;
    let told = control.clone();
    let follow = move |percent: f64| _ = told.reached((percent / 100.0) as f32);
    work.SetProgress(&AsyncActionProgressHandler::new(move |_, percent: windows::core::Ref<f64>| {
        follow(*percent);
        Ok(())
    }))
    .map_err(broken)?;
    while work.Status().map_err(broken)? == AsyncStatus::Started {
        if control.is_stopped() {
            let _ = work.Cancel();
            // It lets go of the files once it has stopped.
            while work.Status().is_ok_and(|status| status == AsyncStatus::Started) {
                thread::sleep(Duration::from_millis(10));
            }
            return Err(Failure::Stopped);
        }
        thread::sleep(Duration::from_millis(30));
    }
    work.GetResults().map_err(broken)
}
