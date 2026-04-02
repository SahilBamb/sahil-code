use crate::usage::TokenUsage;

/// Per-model pricing in USD per million tokens.
#[derive(Debug, Clone, Copy)]
pub struct ModelPricing {
    pub input_per_million: f64,
    pub output_per_million: f64,
    pub cache_read_per_million: f64,
    pub cache_write_per_million: f64,
}

impl ModelPricing {
    pub const fn new(input: f64, output: f64) -> Self {
        Self {
            input_per_million: input,
            output_per_million: output,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
        }
    }

    pub fn cost_for(&self, usage: &TokenUsage) -> f64 {
        let input = usage.input_tokens as f64 * self.input_per_million / 1_000_000.0;
        let output = usage.output_tokens as f64 * self.output_per_million / 1_000_000.0;
        let cache_read = usage.cache_read_input_tokens as f64 * self.cache_read_per_million / 1_000_000.0;
        let cache_write = usage.cache_creation_input_tokens as f64 * self.cache_write_per_million / 1_000_000.0;
        input + output + cache_read + cache_write
    }
}

/// Look up approximate pricing for known models.
pub fn pricing_for_model(model: &str) -> ModelPricing {
    match model {
        m if m.contains("claude-3-5-sonnet") || m.contains("claude-sonnet-4") => ModelPricing {
            input_per_million: 3.0,
            output_per_million: 15.0,
            cache_read_per_million: 0.30,
            cache_write_per_million: 3.75,
        },
        m if m.contains("claude-3-5-haiku") || m.contains("claude-haiku-4") => ModelPricing {
            input_per_million: 0.80,
            output_per_million: 4.0,
            cache_read_per_million: 0.08,
            cache_write_per_million: 1.0,
        },
        m if m.contains("claude-3-opus") || m.contains("claude-opus-4") => ModelPricing {
            input_per_million: 15.0,
            output_per_million: 75.0,
            cache_read_per_million: 1.5,
            cache_write_per_million: 18.75,
        },
        m if m.contains("gpt-4o-mini") => ModelPricing::new(0.15, 0.60),
        m if m.contains("gpt-4o") => ModelPricing::new(2.50, 10.0),
        m if m.contains("gpt-4-turbo") => ModelPricing::new(10.0, 30.0),
        m if m.contains("o1-mini") => ModelPricing::new(3.0, 12.0),
        m if m.contains("o1-preview") || m.contains("o1") => ModelPricing::new(15.0, 60.0),
        _ => ModelPricing::new(0.0, 0.0),
    }
}

/// Accumulates cost across a session.
#[derive(Debug, Clone, Default)]
pub struct CostTracker {
    model: String,
    total_cost: f64,
    turn_costs: Vec<f64>,
}

impl CostTracker {
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            total_cost: 0.0,
            turn_costs: Vec::new(),
        }
    }

    pub fn record_turn(&mut self, usage: &TokenUsage) {
        let pricing = pricing_for_model(&self.model);
        let cost = pricing.cost_for(usage);
        self.turn_costs.push(cost);
        self.total_cost += cost;
    }

    pub fn total_cost(&self) -> f64 {
        self.total_cost
    }

    pub fn last_turn_cost(&self) -> f64 {
        self.turn_costs.last().copied().unwrap_or(0.0)
    }

    pub fn turns(&self) -> usize {
        self.turn_costs.len()
    }

    pub fn format_summary(&self) -> String {
        format!(
            "Cost: ${:.6} total across {} turns (model: {})",
            self.total_cost,
            self.turn_costs.len(),
            self.model
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_cost_for_known_model() {
        let pricing = pricing_for_model("claude-sonnet-4-20250514");
        let usage = TokenUsage {
            input_tokens: 1000,
            output_tokens: 500,
            ..Default::default()
        };
        let cost = pricing.cost_for(&usage);
        assert!(cost > 0.0);
    }

    #[test]
    fn unknown_model_is_free() {
        let pricing = pricing_for_model("local-llama");
        let usage = TokenUsage {
            input_tokens: 1000,
            output_tokens: 500,
            ..Default::default()
        };
        assert_eq!(pricing.cost_for(&usage), 0.0);
    }

    #[test]
    fn cost_tracker_accumulates() {
        let mut tracker = CostTracker::new("gpt-4o");
        tracker.record_turn(&TokenUsage {
            input_tokens: 1000,
            output_tokens: 200,
            ..Default::default()
        });
        tracker.record_turn(&TokenUsage {
            input_tokens: 500,
            output_tokens: 100,
            ..Default::default()
        });
        assert_eq!(tracker.turns(), 2);
        assert!(tracker.total_cost() > 0.0);
        assert!(tracker.format_summary().contains("gpt-4o"));
    }
}
