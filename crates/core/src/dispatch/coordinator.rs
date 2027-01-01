//! Wakes the coordinator of a project and starts its conversations.
//! Doc: docs/gui/agents/coordinator.md

use super::*;
use crate::prompts::PromptKind;
use crate::service::{CoordinatorWork, WAKE_PREFIX};

impl Dispatcher {
    pub(super) fn run_coordinator(&self, svc: &mut Service, config: &Config, key: &str) -> Result<(), Error> {
        match svc.coordinator_work(key)? {
            None => Ok(()),
            Some(CoordinatorWork::Close(chat)) => svc.send_acp(chat, crate::AcpRequestKind::Close, ""),
            Some(CoordinatorWork::Start { choice, reserve }) => {
                let result = self.start_coordinator(svc, config, key, choice, reserve);
                if result.is_err() {
                    svc.fail_coordinator_start(key, true)?;
                }
                result
            }
            Some(CoordinatorWork::Send { chat, text, keys }) => self.wake(svc, config, key, chat, &text, &keys),
        }
    }

    fn start_coordinator(
        &self,
        svc: &mut Service,
        config: &Config,
        key: &str,
        choice: AgentChoice,
        reserve: bool,
    ) -> Result<(), Error> {
        let folder =
            svc.repo_path(key)?.ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
        let choice = config.resolve(choice, RunMode::Acp);
        let context = svc.coordinator_context(key, config.prompt(PromptKind::Coordinator))?;
        let message = format!("{WAKE_PREFIX} Continue as the coordinator of {key}.");
        acp::start_coordinator(svc, &self.home, &self.exe, config, key, &choice, &folder, (&context, &message), reserve)
    }

    fn wake(
        &self,
        svc: &mut Service,
        config: &Config,
        key: &str,
        chat: i64,
        text: &str,
        keys: &[String],
    ) -> Result<(), Error> {
        let s = svc.session(chat)?;
        if s.running {
            return svc.deliver_wake(chat, text, keys, true);
        }
        // The old process saves its end first. The next step tries again.
        if alive(&runs_dir(&self.home), &acp::talk_stem(chat)) {
            return Ok(());
        }
        let started = |svc: &mut Service, _: &AgentSession| svc.deliver_wake(chat, text, keys, false);
        let result = acp::resume_chat_for(svc, &self.home, &self.exe, config, s, text, started);
        if result.is_err() {
            svc.fail_coordinator_start(key, false)?;
        }
        result
    }
}
