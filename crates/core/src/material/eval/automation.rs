//! Select the source once per interval. Pins keep their native units until
//! the destination is known. Macros carry the selected curve through fan-out.
use super::{lookup_live_value, Id, Project, ValueClock};
use crate::mixer::OutParam;
use crate::params::{NodeParam, ParamRef};
use crate::score::{AutomationStep, FrameStep};
use anyhow::Result;

enum Value {
    Normalized(AutomationStep),
    Native(f32),
}

#[derive(Clone, Copy)]
pub(in crate::material) struct Reading<'a> {
    project: &'a Project,
    step: Option<u64>,
    live: &'a [(ParamRef, f32)],
    depth: usize,
}

impl Project {
    pub(in crate::material) fn reading<'a>(
        &'a self,
        step: Option<u64>,
        live: &'a [(ParamRef, f32)],
    ) -> Reading<'a> {
        Reading {
            project: self,
            step,
            live,
            depth: 0,
        }
    }
}

impl Reading<'_> {
    fn driven(self, address: ParamRef) -> Result<Option<AutomationStep>> {
        if let Some(value) = lookup_live_value(self.live, address) {
            return Ok(Some(AutomationStep::hold(value)));
        }
        let (Some(step), Some(driver)) = (self.step, self.project.driver(address)) else {
            return Ok(None);
        };
        let time = step as f64;
        let span = self.project.value_span_depth(
            driver.node,
            ValueClock::interval(time),
            Some(step),
            self.project.override_scope_at(step),
            self.live,
            self.depth,
        )?;
        Ok(Some(span.map(|v| v.clamp(0., 1.))))
    }

    fn pin(self, address: ParamRef) -> Option<f32> {
        self.project.section_value_at(address, self.step?)
    }

    fn trim(self, address: ParamRef) -> Result<Option<Value>> {
        if let Some(native) = self.pin(address) {
            return Ok(Some(Value::Native(native)));
        }
        let Some((mac, binding)) = self.project.controlling_macro(address) else {
            return Ok(None);
        };
        // A Macro can drive a destination, but never another Macro.
        let source = ParamRef::Macro { index: mac.index };
        let control = self
            .driven(source)?
            .unwrap_or_else(|| AutomationStep::hold(self.pin(source).unwrap_or(mac.value)));
        Ok(Some(Value::Normalized(
            control.map(|value| binding.evaluate(value)),
        )))
    }

    fn dynamic(self, address: ParamRef) -> Result<Option<Value>> {
        if let Some(span) = self.driven(address)? {
            return Ok(Some(Value::Normalized(span)));
        }
        self.trim(address)
    }

    fn split_gain(self, address: ParamRef) -> bool {
        address.is_out_gain() && self.project.driver(address).is_some()
    }

    pub(in crate::material) fn gain_scale(self, address: ParamRef) -> Result<AutomationStep> {
        if self.split_gain(address) {
            return Ok(self.driven(address)?.unwrap_or(AutomationStep::hold(1.0)));
        }
        Ok(AutomationStep::hold(1.0))
    }

    fn effective_gain(self, address: ParamRef) -> Option<f32> {
        let trim = match self.trim(address).ok()? {
            Some(Value::Native(native)) => native,
            Some(Value::Normalized(span)) => OutParam::Gain.denormalize(span.start()),
            None => self.project.read_param_native(address)?,
        };
        Some(
            (trim * self.gain_scale(address).ok()?.start())
                .clamp(0., crate::mixer::MAX_CHANNEL_GAIN),
        )
    }

    pub(super) fn native_override(self, address: ParamRef) -> Option<f32> {
        if self.split_gain(address) {
            return self.effective_gain(address);
        }
        match self.dynamic(address).ok()?? {
            Value::Normalized(span) => self.project.denormalize_param(address, span.start()),
            Value::Native(native) => Some(native),
        }
    }

    pub(super) fn normalized(self, address: ParamRef) -> Option<f32> {
        if self.split_gain(address) {
            return self
                .effective_gain(address)
                .map(|gain| OutParam::Gain.normalize(gain));
        }
        self.control(address).ok()?.map(AutomationStep::start)
    }

    /// Gain here is the fader trim. The mixer applies its independent
    /// multiplicative scale after the fader taper.
    pub(in crate::material) fn control(self, address: ParamRef) -> Result<Option<AutomationStep>> {
        let value = if self.split_gain(address) {
            self.trim(address)?
        } else {
            self.dynamic(address)?
        };
        Ok(match value {
            Some(Value::Normalized(span)) => Some(span),
            Some(Value::Native(native)) => self
                .project
                .normalize_param_native(address, native)
                .map(AutomationStep::hold),
            None => self
                .project
                .written_normalized(address)
                .map(AutomationStep::hold),
        })
    }

    pub(in crate::material) fn marker(self, address: ParamRef) -> Result<FrameStep> {
        Ok(match self.dynamic(address)? {
            Some(Value::Normalized(span)) => FrameStep::Normalized(span),
            Some(Value::Native(frame)) => FrameStep::Native(frame.round() as usize),
            None => FrameStep::Written,
        })
    }

    /// A shift can itself read a curve through a Macro. Keep the graph
    /// traversal budget across that edge just as for a direct input.
    pub(super) fn node(
        self,
        node: Id,
        param: NodeParam,
        written: f32,
        depth: usize,
    ) -> Result<f32> {
        let address = ParamRef::Node { node, param };
        Ok(match (Self { depth, ..self }).dynamic(address)? {
            Some(Value::Normalized(span)) => param.denormalize(span.start()),
            Some(Value::Native(native)) => native,
            None => written,
        })
    }
}
