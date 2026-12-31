//! Starts the agents of the review of a plan draft.
//! Doc: docs/business-rules.md

use super::*;
use crate::DraftReview;
use crate::plan::Plan;

/// The planner or the reviewer that a start needs.
struct Agent<'a> {
    owner: SessionOwner,
    choice: &'a AgentChoice,
    plan: &'a Plan,
    prompt: String,
}

impl Dispatcher {
    pub(super) fn start_draft_reviews(&self, svc: &mut Service, config: &Config, key: &str) -> Result<(), Error> {
        // A round that runs for too long stops the review.
        for (review, _, started) in svc.running_draft_reviews(key)? {
            // Read only for a round that runs: `start_project` gives the error of a workflow that is not valid.
            let limit = svc.workflow(key)?.max_minutes * 60;
            if limit > 0 && crate::now() - started > limit {
                svc.fail_draft_review(review.id, "the agent used all the time of the workflow")?;
            }
        }
        // Each round starts one time in a step: a round that waits comes back in a later step.
        let mut seen = Vec::new();
        while let Some(review) = svc.claim_draft_review(key)? {
            if seen.contains(&review.id) {
                svc.delay_draft_review(review.id)?;
                break;
            }
            seen.push(review.id);
            if let Err(error) = self.start_draft_round(svc, config, &review) {
                journal::error("plan.review.start", key, &error);
                svc.fail_draft_review(review.id, &error.to_string())?;
            }
        }
        for id in svc.pending_plan_answers(key)? {
            let plan = svc.plan(id)?;
            if svc.last_session(SessionOwner::Plan(id))?.is_some_and(|s| s.running) {
                continue;
            }
            let prompt = svc.read_plan_answers(id)?;
            let agent = Agent { owner: SessionOwner::Plan(id), choice: &plan.choice, plan: &plan, prompt };
            if let Err(error) = self.start_agent(svc, config, agent, |_, _| Ok(())) {
                journal::error("plan.answer.start", key, &error);
                svc.fail_plan(id, &error.to_string())?;
            }
        }
        Ok(())
    }

    fn start_draft_round(&self, svc: &mut Service, config: &Config, review: &DraftReview) -> Result<(), Error> {
        let plan = svc.plan(review.plan)?;
        let started = |svc: &mut Service, s: &AgentSession| svc.start_draft_review(review, s);
        // A round with no verdict needs the reviewer. The other rounds need the planner.
        if review.verdict.is_none() {
            let reviewer = svc.draft_reviewer(review)?;
            let mut prompt = config
                .prompt(PromptKind::DraftReview)
                .replace("{goal}", &plan.goal)
                .replace("{plan}", &plan.id.to_string());
            if let Some(revision) = review.change {
                prompt = format!(
                    "Plan {id} is approved, and its cards exist. The planner proposes a change: \
                     revision {revision} of the proposal. Call get_plan with plan {id} and read the proposal. Review only \
                     the proposal: does it help the goal, and are the changed cards correct and complete? Do not change \
                     files. Then call review_plan one time: `approve` applies the proposal, and `changes` with a comment \
                     refuses it.\n\nThe goal of the plan:\n{goal}",
                    id = plan.id,
                    goal = plan.goal
                );
            }
            let owner = SessionOwner::DraftReview(plan.id);
            let agent = Agent { owner, choice: &reviewer.choice, plan: &plan, prompt };
            return self.start_agent(svc, config, agent, started);
        }
        let mut prompt = format!(
            "The reviewer asks for changes in the draft of plan {id}. Call get_plan with plan {id}. Then call \
             revise_draft one time: change the cards, or keep them and reply to the comments.",
            id = plan.id
        );
        let answers = svc.read_plan_answers(plan.id)?;
        if !answers.is_empty() {
            prompt = format!("{answers}\n\n{prompt}");
        }
        if let Some(chat) = plan.chat {
            let s = svc.session(chat)?;
            if s.running {
                return svc.send_draft_review(review, &s, &prompt);
            }
            return acp::resume_chat_for(svc, &self.home, &self.exe, config, s, &prompt, started);
        }
        let owner = SessionOwner::Plan(plan.id);
        if let Some(s) = svc.last_session(owner)?.filter(|s| s.running) {
            // The planner still ends its last turn, or its conversation waits for the human. This one closes,
            // so that the planner does one turn. An error: it ended in this moment.
            if s.acp && s.turn == "idle" {
                let _ = svc.send_acp(s.id, crate::AcpRequestKind::Close, "");
            }
            return svc.delay_draft_review(review.id);
        }
        self.start_agent(svc, config, Agent { owner, choice: &plan.choice, plan: &plan, prompt }, started)
    }

    /// Starts a planner or a reviewer with no terminal: in ACP when the agent can, else headless. It
    /// continues the last conversation of the owner when it can.
    fn start_agent(
        &self,
        svc: &mut Service,
        config: &Config,
        agent: Agent,
        started: impl FnOnce(&mut Service, &AgentSession) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let Agent { owner, choice, plan, prompt } = agent;
        let repo = svc
            .repo_path(&plan.project)?
            .ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
        // A reviewer of the project can have no agent: it takes the default agent.
        let mut choice = choice.clone();
        if choice.agent.is_empty() {
            choice.agent = config.default_agent();
        }
        let mode = config.schedule_mode(&choice, None);
        let choice = &config.resolve(choice, mode);
        let resume = svc.last_session(owner)?.is_some_and(|s| s.continues_in(mode));
        if mode == RunMode::Acp {
            return acp::start_with(svc, &self.home, &self.exe, config, owner, choice, &repo, &prompt, resume, started);
        }
        let bin = &choice.agent;
        let command = config.command_for(bin, mode);
        if command.is_empty() {
            return Err(Error::Invalid(format!("{bin} has no headless command")));
        }
        let template = session::with_choice(&command, choice)?;
        let sandbox = svc.sandbox_policy(&plan.project, &repo, bin, &self.home)?;
        let prompt = if resume { prompt } else { svc.member_prompt(choice.member, &prompt)? };
        let template = session::prepare(svc, owner, bin, &template, mode, &repo, resume, choice.member)?;
        let s = svc.last_session(owner)?.ok_or_else(|| Error::NotFound("no conversation".into()))?;
        let run = RunRequest {
            reference: &format!("{}-plan-{}", plan.project, plan.id),
            bin,
            mode,
            template: &template,
            prompt: &prompt,
            repo: &repo,
            runs: &runs_dir(&self.home),
            exe: &self.exe,
            terminal: config.gui.terminal_app,
            session: Some(s.id),
            setup: false,
            sandbox: sandbox.as_ref(),
            member: s.member,
            profile: ToolProfile::of(svc, owner)?,
        };
        let result = started(svc, &s).and_then(|()| run::start(&run).map(|_| ()));
        if result.is_err() {
            session::finish(svc, &Stores::from_env(), &s, None)?;
        }
        result
    }

    /// Starts the first draft of a plan with an automatic review, with no terminal.
    pub fn start_planner(&self, svc: &mut Service, config: &Config, plan: i64, prompt: &str) -> Result<(), Error> {
        let plan = svc.plan(plan)?;
        let owner = SessionOwner::Plan(plan.id);
        let agent = Agent { owner, choice: &plan.choice, plan: &plan, prompt: prompt.to_string() };
        self.start_agent(svc, config, agent, |_, _| Ok(()))
    }
}
