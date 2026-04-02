use claw_tools::ToolSpec;

#[derive(Debug, Clone)]
pub struct ProviderConfig {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub max_tokens: u32,
    pub tool_specs: Vec<ToolSpec>,
}
