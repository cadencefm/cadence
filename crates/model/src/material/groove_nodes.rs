//! A rhythmic filter groove written out as material nodes.

// These were methods of `FilterEnvPreset`; they take the preset as `preset` now.

    /// Convert this groove's step contour into an editable literal Cadence `Values(Normalized)`
    /// node (`Ramp` when `smooth_attack` is true, `Hold` when snappy).
    pub fn to_node(&self, id: Id) -> Node {
        let (len, points) = if self.steps.is_empty() {
            (
                1usize,
                vec![ValuePoint {
                    step: 0,
                    value: 1.0,
                }],
            )
        } else {
            let len = usize::from(self.length)
                .min(self.steps.len())
                .clamp(1, MAX_FILTER_ENV_STEPS);
            let points = self.steps[..len]
                .iter()
                .enumerate()
                .map(|(step, &vel)| ValuePoint {
                    step: step as u32,
                    value: f32::from(vel.min(127)) / 127.0,
                })
                .collect();
            (len, points)
        };
        let name = strip_groove_id_prefix(&self.name).to_string();
        Node::named(
            id,
            if name.is_empty() {
                format!("Groove {:02}", self.id)
            } else {
                name
            },
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: len as u32,
                mode: if self.smooth_attack {
                    ValueMode::Ramp
                } else {
                    ValueMode::Hold
                },
                points,
            },
        )
    }

    /// Convert this groove into project node(s) that preserve exact timing & step values
    /// across `compile_filter_node` for ALL resolutions (`8`, `16`, and `32`):
    /// - `16th`: 1 editable literal `Values(Normalized)` node (`base_id`).
    /// - `8th` / `32nd`: editable literal `Values(Normalized)` (`base_id`) + `TimeScale` wrapper
    ///   (`1/2` for 8th, `2/1` for 32nd) at `wrapper_id`.
    ///
    /// Returns `(nodes_to_add, bound_node_id)`.
    pub fn to_project_nodes(
        &self,
        base_id: Id,
        wrapper_id: Id,
        base_name: String,
        wrapper_name: Option<String>,
    ) -> (Vec<Node>, Id) {
        let mut base = self.to_node(base_id);
        base.name = Some(base_name.clone());
        match self.resolution {
            8 | 32 => {
                let (num, den, suffix) = if self.resolution == 32 {
                    (2, 1, "1/32")
                } else {
                    (1, 2, "1/8")
                };
                let wrap_name = wrapper_name.unwrap_or_else(|| format!("{base_name} {suffix}"));
                let wrapper = Node::named(
                    wrapper_id,
                    wrap_name,
                    NodeBody::Apply {
                        op: TransformOp::TimeScale { num, den },
                        bypassed: false,
                        main: base_id,
                        side: Vec::new(),
                    },
                );
                (vec![base, wrapper], wrapper_id)
            }
            _ => (vec![base], base_id),
        }
    }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_steps_and_high_velocities_compile_and_convert_to_node_safely() {
        let empty = FilterEnvPreset {
            id: 3,
            name: "Empty".into(),
            category: "Test".into(),
            resolution: 16,
            length: 4,
            smooth_attack: false,
            steps: Vec::new(),
        };
        assert_eq!(empty.compile(), CompiledFilterPattern::neutral());
        let node = empty.to_node(42);
        let NodeBody::Values { period, points, .. } = node.body else {
            panic!("expected Values node");
        };
        assert_eq!(period, 1);
        assert_eq!(points.len(), 1);

        let loud = FilterEnvPreset {
            id: 4,
            name: "Loud".into(),
            category: "Test".into(),
            resolution: 16,
            length: 2,
            smooth_attack: true,
            steps: vec![255, 200],
        };
        let compiled = loud.compile();
        assert_eq!(compiled.steps[0], 127);
        assert_eq!(compiled.steps[1], 127);
        let NodeBody::Values { points, .. } = loud.to_node(43).body else {
            panic!("expected Values node");
        };
        assert!((points[0].value - 1.0).abs() < 1e-6);
        assert!((points[1].value - 1.0).abs() < 1e-6);
    }
}
