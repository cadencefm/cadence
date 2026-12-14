//! The names of the modes the signal crate defines.

crate::describe_choice! {
    cadence_dsp::osc::Waveform {
        Sine => ("sine", "Sine", ["0", "sin"]),
        Triangle => ("triangle", "Triangle", ["1", "tri"]),
        Saw => ("saw", "Saw", ["2", "sawtooth"]),
        Pulse => ("pulse", "Pulse", ["3", "square", "sqr"]),
    }
}

crate::describe_choice! {
    cadence_dsp::filter::FilterMode {
        LowPass => ("low_pass", "Low-pass", ["0", "lp", "lp12", "lp_12", "lowpass", "low_pass_12", "lowpass12"]),
        BandPass => ("band_pass", "Band-pass", ["1", "bp", "bandpass"]),
        HighPass => ("high_pass", "High-pass", ["2", "hp", "highpass"]),
        AcidLowPass => ("acid_low_pass", "Acid LP", ["3", "acid", "303", "acid_lp", "acidlp"]),
        LowPass6 => ("low_pass_6", "LP 6dB", ["4", "lp6", "lp_6", "lp6db", "lp_6db", "lowpass6", "low_pass6", "1pole", "one_pole", "6db"]),
    }
}

crate::describe_choice! {
    cadence_dsp::resonator::ResonatorMode {
        String => ("string", "String", ["0", "str", "pluck", "wire"]),
        Bar => ("bar", "Bar", ["1", "marimba", "beam", "chime", "vibe"]),
        Membrane => ("membrane", "Membrane", ["2", "mem", "drum", "head", "skin"]),
        Plate => ("plate", "Plate", ["3", "plt", "cymbal", "gong", "bell", "metal"]),
    }
}

crate::describe_choice! {
    cadence_dsp::env::TriggerMode {
        Gate => ("gate", "Gate", ["0", "adsr"]),
        OneShot => ("one_shot", "One-shot", ["1", "oneshot", "perc", "trigger"]),
    }
}

crate::describe_choice! {
    cadence_dsp::noise::NoiseColor {
        White => ("white", "White", ["0", "w"]),
        Pink => ("pink", "Pink", ["1", "p"]),
    }
}

crate::describe_choice! {
    cadence_dsp::env::EnvMode {
        Adsr => ("adsr", "ADSR", ["0"]),
        HoldDecay => ("hold_decay", "Hold-Decay", ["1", "holddecay", "hd", "hold", "decay", "perc"]),
    }
}

crate::describe_choice! {
    cadence_dsp::delay::DelayMode {
        PingPong => ("ping_pong", "Ping-Pong", ["0", "pingpong", "pp", "ping"]),
        Stereo => ("stereo", "Stereo", ["1", "dual", "st"]),
    }
}

crate::describe_choice! {
    cadence_dsp::saturate::DriveMode {
        Tape => ("tape", "Tape", ["0", "tube", "warm", "soft", "analog"]),
        HardClip => ("hard_clip", "Hard Clip", ["1", "hardclip", "hard", "clip", "dist", "diode", "fuzz"]),
        Fold => ("fold", "Fold", ["2", "wavefold", "wave_fold", "west", "west_coast"]),
    }
}

crate::describe_choice! {
    cadence_dsp::sampler_voice::SampleLoopMode {
        Off => ("off", "One-Shot / Off", ["0", "none", "one_shot", "oneshot"]),
        Forward => ("forward", "Forward Loop", ["1", "fwd", "loop"]),
        PingPong => ("ping_pong", "Ping-Pong", ["2", "pingpong", "pp"]),
    }
}
