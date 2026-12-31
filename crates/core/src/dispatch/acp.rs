//! The process of an ACP conversation: the start of its files, the agent and the end.
//! Doc: docs/business-rules.md

use super::*;
use crate::acp::{self, Asks, End, Job, Limits, Talk};

/// The process of a conversation of a project closes after this time with no work.
const CHAT_IDLE: Duration = Duration::from_secs(60 * 60);

/// The variable of `claude-agent-acp` for the text of the thinking.
const THINKING: &str = "CLAUDE_CODE_THINKING_DISPLAY";

/// The name of the files of a conversation that has no run: "Run agent", a plan and a chat.
pub(super) fn talk_stem(session: i64) -> String {
    format!("acp-{session}")
}

/// Saves the conversation of a start and writes the script and the job of its process. With `kept`, the
/// agent continues this conversation of another owner; with `resume`, the last one of `owner`.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    owner: SessionOwner,
    choice: &AgentChoice,
    folder: &Path,
    prompt: &str,
    kept: Option<&AgentSession>,
    resume: bool,
) -> Result<AgentSession, Error> {
    check_command(config, choice)?;
    let agent = &choice.agent;
    let new = !resume && !matches!((kept, owner), (Some(_), SessionOwner::Run(_)));
    let mut old = None;
    if let (Some(s), SessionOwner::Run(run)) = (kept, owner) {
        svc.adopt_session(s.id, run)?;
        old = Some(s.id);
    } else if resume {
        let last = svc.last_session(owner)?.filter(|s| s.continues_in(RunMode::Acp));
        let last =
            last.ok_or_else(|| Error::Invalid("the agent cannot continue its conversation; start over".into()))?;
        svc.resume_session(last.id)?;
    } else {
        svc.open_session(owner, agent, choice.member, "", folder)?;
    }
    let s = svc.last_session(owner)?.ok_or_else(|| Error::NotFound("no conversation".into()))?;
    svc.mark_acp(s.id)?;
    // A refused start, for example by the sandbox, must not leave an open conversation.
    // Only a new conversation gets the context of the member.
    let context = if new { svc.member_context(s.member)? } else { String::new() };
    if let Err(e) = write_files(svc, home, exe, config, &s, choice, [&context, ""], prompt) {
        cancel_start(svc, &s, e)?;
    }
    // The human also sees the messages before the change of the owner.
    if let Some(from) = old.map(|id| acp::events_path(home, id)).filter(|f| f.is_file()) {
        std::fs::copy(from, acp::events_path(home, s.id)).map_err(start_error)?;
    }
    svc.session(s.id)
}

fn start_error(e: std::io::Error) -> Error {
    Error::Invalid(format!("cannot start the agent: {e}"))
}

/// Returns an error when Kartaro cannot start an ACP conversation with `choice`.
fn check_command(config: &Config, choice: &AgentChoice) -> Result<(), Error> {
    let agent = &choice.agent;
    let template = config.command_for(agent, RunMode::Acp);
    if template.is_empty() {
        return Err(Error::Invalid(format!("{agent} has no ACP command; write one in Settings → Agents")));
    }
    if !choice.profile.is_empty() {
        return Err(Error::Invalid(format!(
            "the ACP command of {agent} cannot take the agent profile {}",
            choice.profile
        )));
    }
    let bin = template.split(' ').next().unwrap_or_default();
    if !bin.contains(std::path::is_separator)
        && crate::connect::find_on_path(bin, platform::login_shell_path()).is_none()
    {
        let hint = acp::install_hint(agent).map(|h| format!("; install it: {h}")).unwrap_or_default();
        return Err(Error::Invalid(format!("{bin} is not installed{hint}")));
    }
    Ok(())
}

/// Writes the script and the job of the process of the conversation `s`.
#[allow(clippy::too_many_arguments)]
fn write_files(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    s: &AgentSession,
    choice: &AgentChoice,
    [member_context, context]: [&str; 2],
    prompt: &str,
) -> Result<(), Error> {
    let (agent, runs, io) = (&choice.agent, runs_dir(home), start_error);
    let template = config.command_for(agent, RunMode::Acp);
    platform::shell_ready().map_err(|e| io(std::io::Error::other(e)))?;
    std::fs::create_dir_all(&runs).map_err(io)?;
    let stem = stem_of(s);
    let skip = config.skip_permissions.iter().any(|b| b == agent);
    let (context, member_context) = (context.to_string(), member_context.to_string());
    let sandbox = svc.sandbox_policy(&s.project, &s.folder, agent, home)?;
    let own_sandbox = sandbox.as_ref().is_some_and(|policy| policy.own);
    let job = Job { prompt: prompt.to_string(), context, member_context, choice: choice.clone(), skip, own_sandbox };
    let job = serde_json::to_string(&job).map_err(|e| Error::Invalid(e.to_string()))?;
    std::fs::write(runs.join(format!("{stem}.json")), job).map_err(io)?;
    if let SessionOwner::Run(id) = s.owner {
        svc.set_run_sandbox(id, sandbox.is_some())?;
    }
    let sandbox = sandbox.map(|policy| crate::sandbox::Policy { talk: Some(s.id), ..policy });
    let request = RunRequest {
        reference: "",
        bin: agent,
        mode: RunMode::Acp,
        template: &template,
        prompt: "",
        repo: &s.folder,
        runs: &runs,
        exe,
        terminal: config.gui.terminal_app,
        session: None,
        setup: false,
        sandbox: sandbox.as_ref(),
        member: s.member,
        profile: ToolProfile::of(svc, s.owner)?,
    };
    run::write_script(&request, &platform::new_script_path(&runs, &stem), None).map_err(io)
}

fn stem_of(s: &AgentSession) -> String {
    match s.owner {
        SessionOwner::Run(id) => run_stem(id),
        SessionOwner::Schedule(id) => schedule_stem(id),
        SessionOwner::Task(_) | SessionOwner::Plan(_) | SessionOwner::Chat(_) | SessionOwner::DraftReview(_) => {
            talk_stem(s.id)
        }
    }
}

/// Starts an agent of "Run agent" or of a plan in an ACP conversation. An empty prompt with `resume`
/// waits for a message of the human.
#[allow(clippy::too_many_arguments)]
pub fn start_talk(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    owner: SessionOwner,
    choice: &AgentChoice,
    folder: &Path,
    prompt: &str,
    resume: bool,
) -> Result<i64, Error> {
    let s = prepare(svc, home, exe, config, owner, choice, folder, prompt, None, resume)?;
    spawn_talk(svc, home, exe, &s)?;
    Ok(s.id)
}

/// `start_talk` that calls `started` before the process of the agent starts.
#[allow(clippy::too_many_arguments)]
pub(super) fn start_with(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    owner: SessionOwner,
    choice: &AgentChoice,
    folder: &Path,
    prompt: &str,
    resume: bool,
    started: impl FnOnce(&mut Service, &AgentSession) -> Result<(), Error>,
) -> Result<(), Error> {
    let s = prepare(svc, home, exe, config, owner, choice, folder, prompt, None, resume)?;
    if let Err(e) = started(svc, &s) {
        return cancel_start(svc, &s, e);
    }
    spawn_talk(svc, home, exe, &s)
}

/// Starts the ended conversation `s` of a project again with `prompt`, after `started`.
pub(super) fn resume_chat_for(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    s: AgentSession,
    prompt: &str,
    started: impl FnOnce(&mut Service, &AgentSession) -> Result<(), Error>,
) -> Result<(), Error> {
    let s = prepare_chat_resume(svc, home, exe, config, s, prompt)?;
    if let Err(e) = started(svc, &s) {
        return cancel_start(svc, &s, e);
    }
    spawn_talk(svc, home, exe, &s)
}

/// Starts the process of the conversation `s`. When the process fails, the conversation shows its error.
fn spawn_talk(svc: &mut Service, home: &Path, exe: &Path, s: &AgentSession) -> Result<(), Error> {
    let args = ["acp-exec".to_string(), s.id.to_string()];
    let log = runs_dir(home).join(format!("{}.log", stem_of(s)));
    let before = exec::size(&log);
    let started = platform::open_log(&log).and_then(|errors| super::spawn_process(exe, home, &args, errors.into()));
    let mut child = match started {
        Ok(child) => child,
        Err(e) => return cancel_start(svc, s, start_error(e)),
    };
    let events = acp::events_path(home, s.id);
    // The thread also collects the exit status, so the process does not stay as a zombie.
    std::thread::spawn(move || {
        let result = child.wait();
        if result.as_ref().is_ok_and(|status| !status.success()) {
            let output = exec::failed_output(&log, before, &result);
            acp::write_failure(&events, &output).or_log("acp.failure");
        }
    });
    Ok(())
}

/// Ends the conversation `s` whose process did not start.
fn cancel_start(svc: &mut Service, s: &AgentSession, e: Error) -> Result<(), Error> {
    svc.end_talk(s.id)?;
    session::finish(svc, &Stores::from_env(), s, None)?;
    Err(e)
}

/// Starts a conversation of the project `project` with no card. The agent gets only `message`. With
/// `context`, it also gets the instructions and the memory of the project.
#[allow(clippy::too_many_arguments)]
pub fn start_chat(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    project: &str,
    choice: &AgentChoice,
    folder: &Path,
    context: bool,
    message: &str,
) -> Result<i64, Error> {
    let message = message.trim();
    check_message(message)?;
    check_command(config, choice)?;
    let project_context = if context { svc.project_context(project)? } else { String::new() };
    let id = svc.open_chat(project, choice, message, folder)?;
    // The context of the member goes always; the option is only for the project.
    let member_context = svc.member_context(choice.member)?;
    launch_chat(svc, home, exe, config, id, choice, [&member_context, &project_context], message)?;
    Ok(id)
}

/// Starts a new conversation for the coordinator of `project`. The conversation gets the authority before
/// its process starts. `text` is the context and the first message.
#[allow(clippy::too_many_arguments)]
pub(super) fn start_coordinator(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    project: &str,
    choice: &AgentChoice,
    folder: &Path,
    text: (&str, &str),
    reserve: bool,
) -> Result<(), Error> {
    check_command(config, choice)?;
    let (context, message) = text;
    let id = svc.open_chat(project, choice, "Coordinator", folder)?;
    if let Err(e) = svc.switch_coordinator(project, id, reserve) {
        let s = svc.session(id)?;
        return cancel_start(svc, &s, e);
    }
    launch_chat(svc, home, exe, config, id, choice, ["", context], message)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn start_plan_change(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    plan: &crate::plan::Plan,
    repo: &Path,
    request: &crate::PlanChangeRequest,
    resume: bool,
) -> Result<(), Error> {
    let owner = SessionOwner::Plan(plan.id);
    let s = prepare(svc, home, exe, config, owner, &plan.choice, repo, "", None, resume)?;
    queue_plan_change(svc, home, exe, &s, request)
}

fn queue_plan_change(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    s: &AgentSession,
    request: &crate::PlanChangeRequest,
) -> Result<(), Error> {
    if let Err(e) = svc.start_plan_change_request(request, s) {
        return cancel_start(svc, s, e);
    }
    spawn_talk(svc, home, exe, s)
}

pub(super) fn request_chat_change(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    id: i64,
    request: &crate::PlanChangeRequest,
) -> Result<(), Error> {
    let s = svc.session(id)?;
    if s.running {
        return svc.start_plan_change_request(request, &s);
    }
    let s = prepare_chat_resume(svc, home, exe, config, s, "")?;
    queue_plan_change(svc, home, exe, &s, request)
}

/// The job of the last start of the conversation `id` of a project.
fn saved_job(home: &Path, id: i64) -> Option<Job> {
    let text = std::fs::read_to_string(runs_dir(home).join(format!("{}.json", talk_stem(id)))).ok()?;
    serde_json::from_str(&text).ok()
}

/// The agent, the model and the effort of the conversation `id` of a project.
pub(crate) fn chat_choice(home: &Path, id: i64) -> Option<AgentChoice> {
    saved_job(home, id).map(|job| job.choice)
}

/// Starts the agent of the ended conversation `id` of a project again, with `message`. The agent, the
/// model and the effort do not change.
pub fn continue_chat(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    id: i64,
    message: &str,
) -> Result<(), Error> {
    let message = message.trim();
    check_message(message)?;
    let s = svc.session(id)?;
    let s = prepare_chat_resume(svc, home, exe, config, s, message)?;
    svc.keep_chat_message(id, message)?;
    spawn_talk(svc, home, exe, &s)
}

fn prepare_chat_resume(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    s: AgentSession,
    message: &str,
) -> Result<AgentSession, Error> {
    let id = s.id;
    let (choice, member_context, context) = saved_job(home, id).map_or_else(
        || (config.resolve(AgentChoice::of(&s.agent), RunMode::Acp), String::new(), String::new()),
        |job| (job.choice, job.member_context, job.context),
    );
    // The conversation of the agent has the context already, unless the first start failed.
    let context = if s.session.is_empty() { [member_context.as_str(), context.as_str()] } else { ["", ""] };
    check_command(config, &choice)?;
    // The old process saves the end of the conversation after its agent stops. That end would close the new start.
    if !s.running && alive(&runs_dir(home), &talk_stem(id)) {
        return Err(Error::Invalid("the agent of this conversation still stops; try again in some seconds".into()));
    }
    svc.reopen_chat(id)?;
    let s = svc.session(id)?;
    write_files(svc, home, exe, config, &s, &choice, context, message).or_else(|e| cancel_start(svc, &s, e))?;
    Ok(s)
}

#[allow(clippy::too_many_arguments)]
fn launch_chat(
    svc: &mut Service,
    home: &Path,
    exe: &Path,
    config: &Config,
    id: i64,
    choice: &AgentChoice,
    context: [&str; 2],
    message: &str,
) -> Result<(), Error> {
    let s = svc.session(id)?;
    match write_files(svc, home, exe, config, &s, choice, context, message) {
        Ok(()) => spawn_talk(svc, home, exe, &s),
        Err(e) => cancel_start(svc, &s, e),
    }
}

/// Runs the agent of the last conversation of `owner` and waits for its end. The text is the error output.
pub(super) fn talk(svc: &mut Service, home: &Path, owner: SessionOwner, limits: Limits) -> (End, String) {
    let fail = |e: String| (End::Failed(e), String::new());
    let s = match svc.last_session(owner) {
        Ok(Some(s)) => s,
        Ok(None) => return fail("the conversation does not exist".into()),
        Err(e) => return fail(e.to_string()),
    };
    let (runs, stem) = (runs_dir(home), stem_of(&s));
    let script = platform::script_path(&runs, &stem);
    let errors = runs.join(format!("{stem}.log"));
    let before = exec::size(&errors);
    let start = || -> std::io::Result<(Job, Child)> {
        let job = std::fs::read_to_string(runs.join(format!("{stem}.json")))?;
        let (program, args) = platform::script_program(&script);
        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(platform::open_log(&errors)?);
        // An agent can start `kartaro` with the variable of its own conversation, so it never stays.
        command.env_remove("KARTARO_TALK");
        if Asks::of(&s.agent) == Asks::Env {
            command.env("KARTARO_TALK", s.id.to_string());
        }
        // Claude gives no text of its thinking without this. The value of the user stays.
        if s.agent == "claude" && std::env::var_os(THINKING).is_none() {
            command.env(THINKING, "summarized");
        }
        Ok((serde_json::from_str(&job)?, platform::spawn_tree(&mut command)?))
    };
    let (job, mut child) = match start() {
        Ok(started) => started,
        Err(e) => return fail(format!("cannot run the agent: {e}")),
    };
    std::fs::write(pid_file(&script), child.id().to_string()).or_log("agent.pid");
    let end = match (child.stdin.take(), child.stdout.take()) {
        (Some(input), Some(output)) => {
            match Talk::new(svc, s.id, (input, output), &acp::events_path(home, s.id), job.skip, limits) {
                Ok(mut talk) => talk.run(&job, &s.session, &s.folder),
                Err(e) => End::Failed(format!("cannot run the agent: {e}")),
            }
        }
        _ => End::Failed("cannot run the agent: no pipes".into()),
    };
    exec::stop(child, stop_grace(home)).or_log("agent.stop");
    journal::remove_file(&pid_file(&script));
    let mut output = exec::text_after(&errors, before);
    if let End::Failed(e) = &end {
        output += e;
    }
    (end, output)
}

/// Saves the end and the use of a conversation.
pub(super) fn finish(svc: &mut Service, home: &Path, s: &AgentSession, end: Option<i64>) -> Result<(), Error> {
    session::finish(svc, &Stores::from_env(), s, end)?;
    if let Some(cost) = acp::last_cost(&acp::events_path(home, s.id)) {
        svc.save_talk_cost(s.id, cost)?;
    }
    svc.end_talk(s.id)
}

/// The process of a conversation with no run (`kartaro acp-exec <id>`).
pub fn exec_talk(svc: &mut Service, home: &Path, id: i64) -> Result<(), Error> {
    exec_talk_with(svc, home, id, CHAT_IDLE)
}

/// `exec_talk` with another time than `CHAT_IDLE`. Only the tests use it.
#[doc(hidden)]
pub fn exec_talk_with(svc: &mut Service, home: &Path, id: i64, idle: Duration) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot run the agent: {e}"));
    let lock = lock_file(&runs_dir(home), &talk_stem(id)).map_err(io)?;
    // A dispatcher can hold the shared lock for a moment (`alive`), so wait for it.
    lock.lock().map_err(io)?;
    let s = svc.session(id)?;
    if !s.running {
        return Err(Error::Invalid(format!("the conversation {id} ended")));
    }
    journal::info("agent.start", "", format!("{} (conversation {id})", s.agent));
    let owner = s.owner;
    // The human ends the plan: its agent has no more work.
    let finished = |svc: &Service| match owner {
        SessionOwner::Plan(plan) => {
            !svc.plan(plan).is_ok_and(|p| p.state.open()) && !svc.plan_change_in_progress(plan).unwrap_or(false)
        }
        _ => false,
    };
    // A new start or a deleted owner closes the conversation.
    let stop = |svc: &Service, _: bool| !svc.last_session(owner).is_ok_and(|l| l.is_some_and(|l| l.id == id));
    let idle_chat = matches!(owner, SessionOwner::Chat(_));
    if let Err(e) = exec::set_up_session(svc, home, &s, true) {
        finish(svc, home, &svc.session(id)?, Some(crate::now()))?;
        return Err(Error::Invalid(e));
    }
    let grace = if idle_chat { idle } else { Duration::ZERO };
    // The planner and the reviewer of a review do one turn. The dispatcher starts them again.
    let one_turn = match owner {
        SessionOwner::DraftReview(_) => true,
        SessionOwner::Plan(plan) => {
            svc.draft_review_running(plan)?
                || (svc.plan(plan)?.state == crate::plan::PlanState::Planning
                    && svc.draft_review_settings(plan)?.is_some())
        }
        _ => false,
    };
    let limits = Limits { stop: &stop, finished: &finished, one_turn, fail: false, grace, idle_chat };
    let (end, output) = talk(svc, home, owner, limits);
    journal::info("agent.end", "", format!("conversation {id}: {end:?}"));
    let failed = matches!(end, End::Failed(_));
    if failed {
        // Before `finish`: a coordinator with an ended conversation gives its events to the human.
        let s = svc.session(id)?;
        let until = quota::limit_until(&Stores::from_env(), &s.agent, &s.session, &output);
        svc.fail_coordinator(id, until)?;
    }
    finish(svc, home, &svc.session(id)?, Some(crate::now()))?;
    let reason = match end {
        End::Failed(e) => e,
        _ => "the agent ended".into(),
    };
    let until = match svc.session(id) {
        Ok(s) if failed => quota::limit_until(&Stores::from_env(), &s.agent, &s.session, &output),
        _ => None,
    };
    svc.end_draft_review_agent(id, &reason, until)?;
    if let SessionOwner::Plan(plan) = owner
        && !svc.plan_waits_for_answer(plan)?
    {
        svc.fail_plan(plan, &reason)?;
    }
    Ok(())
}
