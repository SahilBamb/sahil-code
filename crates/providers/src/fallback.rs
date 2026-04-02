use claw_core::{ApiClient, ApiRequest, AssistantEvent, RuntimeError};

/// Wraps multiple providers and tries them in order, falling back on errors.
pub struct FallbackProvider {
    providers: Vec<Box<dyn ApiClient>>,
    max_retries: usize,
}

impl FallbackProvider {
    pub fn new(providers: Vec<Box<dyn ApiClient>>) -> Self {
        let count = providers.len();
        Self {
            providers,
            max_retries: count,
        }
    }

    pub fn with_max_retries(mut self, n: usize) -> Self {
        self.max_retries = n;
        self
    }
}

impl ApiClient for FallbackProvider {
    fn stream(&mut self, request: ApiRequest) -> Result<Vec<AssistantEvent>, RuntimeError> {
        let mut last_error = None;
        let attempts = self.max_retries.min(self.providers.len());

        for i in 0..attempts {
            match self.providers[i].stream(request.clone()) {
                Ok(events) => return Ok(events),
                Err(e) => {
                    eprintln!("[fallback] Provider {} failed: {e}", i);
                    last_error = Some(e);
                }
            }
        }

        Err(last_error.unwrap_or_else(|| RuntimeError::new("no providers configured")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claw_core::{TokenUsage, AssistantEvent};

    struct FailingApi;
    impl ApiClient for FailingApi {
        fn stream(&mut self, _: ApiRequest) -> Result<Vec<AssistantEvent>, RuntimeError> {
            Err(RuntimeError::new("always fails"))
        }
    }

    struct SuccessApi;
    impl ApiClient for SuccessApi {
        fn stream(&mut self, _: ApiRequest) -> Result<Vec<AssistantEvent>, RuntimeError> {
            Ok(vec![
                AssistantEvent::TextDelta("ok".into()),
                AssistantEvent::Usage(TokenUsage::default()),
                AssistantEvent::MessageStop,
            ])
        }
    }

    #[test]
    fn falls_through_to_second_provider() {
        let mut fb = FallbackProvider::new(vec![
            Box::new(FailingApi),
            Box::new(SuccessApi),
        ]);

        let result = fb.stream(ApiRequest {
            system_prompt: vec![],
            messages: vec![],
        });
        assert!(result.is_ok());
    }

    #[test]
    fn all_fail_returns_error() {
        let mut fb = FallbackProvider::new(vec![
            Box::new(FailingApi),
            Box::new(FailingApi),
        ]);

        let result = fb.stream(ApiRequest {
            system_prompt: vec![],
            messages: vec![],
        });
        assert!(result.is_err());
    }
}
