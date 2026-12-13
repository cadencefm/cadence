//! Lifetimes of interaction messages, independent of the device and recording state.
use crate::{capture_session::CaptureSession, state::ActiveOverlay};

#[derive(Default)]
enum Line {
    #[default]
    Empty,
    Message(String),
    Preview(String),
}

/// Restorable interaction feedback for a temporary command. Hardware faults
/// and recording state aren't part of a navigation checkpoint.
#[derive(Default)]
pub(crate) struct Feedback {
    line: Line,
    radial: Option<String>,
}

impl Feedback {
    fn text(&self) -> &str {
        if let Some(prompt) = &self.radial {
            return prompt;
        }
        match &self.line {
            Line::Message(text) | Line::Preview(text) => text,
            Line::Empty => "",
        }
    }

    pub(crate) fn status<'a>(
        &'a self,
        capture: &'a CaptureSession,
        take: &'a crate::TakeSession,
    ) -> &'a str {
        let line = self.text();
        if line.is_empty() {
            take.recovery_notice()
                .or_else(|| capture.active_fault())
                .or_else(|| take.cleanup_warning())
                .unwrap_or_default()
        } else {
            line
        }
    }

    /// A subsequent CC can replace the interaction line in the same drain.
    /// Keep an incomplete recording visible until the user disarms it.
    pub(crate) fn projected_status(
        &self,
        capture: &CaptureSession,
        take: &crate::TakeSession,
        ready: bool,
    ) -> String {
        let text = self.status(capture, take);
        let mut status = String::new();
        for warning in [
            (!ready).then_some("REQUIRED SAMPLE UNAVAILABLE"),
            capture.recording().recovery_notice(),
            take.cleanup_warning(),
            capture.midi().recording_warning(),
        ]
        .into_iter()
        .flatten()
        .filter(|&warning| warning != text)
        {
            status.push_str(warning);
            status.push_str(" · ");
        }
        status.push_str(text);
        status
    }

    /// The previous interaction stops describing the workspace once navigation succeeds.
    pub(crate) fn navigated(&mut self, message: Option<String>) {
        match message {
            Some(message) => self.show(message),
            None => self.clear(),
        }
    }

    pub(crate) fn show(&mut self, message: String) {
        self.radial = None;
        self.line = Line::Message(message);
    }

    pub(crate) fn append(&mut self, suffix: &str) {
        if let Some(prompt) = &mut self.radial {
            prompt.push_str(suffix);
        } else {
            match &mut self.line {
                Line::Message(line) | Line::Preview(line) => line.push_str(suffix),
                Line::Empty => self.show(suffix.to_owned()),
            }
        }
    }

    pub(crate) fn prepend_warning(&mut self, warning: String) {
        if self.text().is_empty() {
            self.show(warning);
        } else {
            self.show(format!("{warning} · {}", self.text()));
        }
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// A radial owns its prompt until its last ring closes. Other overlays
    /// replace their transient feedback as soon as dismissal begins.
    pub(crate) fn dismissing(&mut self, overlay: &ActiveOverlay) {
        if !matches!(overlay, ActiveOverlay::Radial(_)) {
            self.clear();
        }
    }

    pub(crate) fn show_radial(&mut self, prompt: String) {
        self.radial = Some(prompt);
    }

    pub(crate) fn close_radial(&mut self) {
        self.radial = None;
    }

    pub(crate) fn preview(&mut self, banner: String) {
        self.finish_preview();
        if !banner.is_empty() {
            self.line = Line::Preview(banner);
            self.radial = None;
        }
    }

    pub(crate) fn finish_preview(&mut self) {
        if matches!(self.line, Line::Preview(_)) {
            self.line = Line::Empty;
        }
    }

    pub(crate) fn suspend(&mut self) -> Self {
        std::mem::take(self)
    }

    pub(crate) fn restore(&mut self, saved: Self) {
        *self = saved;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_recording_fault_survives_navigation_and_new_feedback() {
        let mut app =
            crate::App::new_in_memory(crate::Project::demo(), "feedback.json".into()).unwrap();
        app.hardware(crate::HardwareOp::ConfigureAudioInput {
            device: crate::AudioInputDeviceChoice::Named("Input".into()),
            mode: None,
            latency_ms: None,
            monitor: None,
        })
        .unwrap();
        let out = app
            .hardware(crate::HardwareOp::StartAudioRecord(
                crate::StartRecordingOpts {
                    mode: Some(crate::RecordingMode::Free),
                    name: None,
                    target: Some(crate::BounceTarget::NewSampler),
                    place_in_arrange: Some(false),
                    bars: None,
                },
            ))
            .unwrap();
        let Some(crate::RecordingHostCommand::Arm { request }) = out.recording_command else {
            panic!("arm capture")
        };
        app.reject_recording_arm(&request, "No space".into());
        assert!(app.status().contains("No space"));
        app.set_status("Working");
        assert_eq!(app.status(), "Working");
        app.press_keys(["?", "Esc"]).unwrap();
        assert!(app.status().contains("No space"));
        let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
        assert!(frame.chrome.status_alert);
    }

    #[test]
    fn closing_prompts_does_not_discard_newer_feedback_with_identical_text() {
        let mut feedback = Feedback::default();
        feedback.preview("Take".into());
        feedback.show("Take".into());
        feedback.finish_preview();
        assert_eq!(feedback.text(), "Take");
        feedback.show_radial("Choose".into());
        feedback.show("Choose".into());
        feedback.close_radial();
        assert_eq!(feedback.text(), "Choose");

        feedback.preview("Playing".into());
        feedback.show_radial("Tune".into());
        feedback.finish_preview();
        assert_eq!(feedback.text(), "Tune");
        feedback.close_radial();
        assert_eq!(feedback.text(), "");
    }
}
