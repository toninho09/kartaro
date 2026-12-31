//! The start of the board: the state, the watcher and the screenshot.
//! Doc: docs/gui/system/platforms.md

use super::reviewer_picker::{ReviewerPicker, ReviewersPicked};
use super::*;

impl KartaroApp {
    /// `config` is the content of `config.toml`. `Err` gives the text of the error toast; the app then
    /// starts with the default config.
    pub fn new(
        svc: Service,
        config: Result<Config, String>,
        opts: RunOptions,
        extra: Option<windows::Extra>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // The time before this mark is the window and the GPU of GPUI.
        crate::mark("window and GPU");
        let started = opts.started;
        let bench_scroll = opts.bench_scroll;
        let bench_poll = opts.bench_poll;
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filter cards… (for example tag:ux)"));
        let archive_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search archived cards…"));
        let plan_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search plans…").clean_on_escape());
        let project_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Project name"));
        let project_search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a project"));
        let group_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example Work"));
        let delete_key_input = cx.new(|cx| InputState::new(window, cx));
        let view_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example Urgent"));
        let terminal_name_input = cx.new(|cx| InputState::new(window, cx));
        let view_query_input = cx.new(|cx| InputState::new(window, cx).placeholder("priority:<=P1 is:open"));
        let my_tasks_input = cx.new(|cx| InputState::new(window, cx).placeholder("is:human is:open"));
        let alert_command_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Shell command that sends an alert. Empty: off."));
        let telegram_token_input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("123456:ABC…"));
        let slack_webhook_input =
            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("https://hooks.slack.com/services/…"));
        let slack_token_input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("xoxb-…"));
        let slack_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search a channel"));
        let ntfy_server_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://ntfy.sh"));
        let ntfy_topic_input = cx.new(|cx| InputState::new(window, cx).placeholder("Generate one, or type yours"));
        let ntfy_token_input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("tk_…"));
        let alert_delay_input = cx.new(|cx| InputState::new(window, cx).placeholder("5"));
        let custom_agent_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example aider"));
        let wip_limit_input = cx.new(|cx| InputState::new(window, cx).placeholder("0"));
        let log_search = cx.new(|cx| InputState::new(window, cx).placeholder("Card, operation or text"));
        let terminal_font_input = cx.new(|cx| InputState::new(window, cx).placeholder("13"));
        let terminal_idle_input = cx.new(|cx| InputState::new(window, cx).placeholder("5"));
        let code_font_input = cx.new(|cx| InputState::new(window, cx).placeholder("13"));
        let setup_command_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("For example cp \"$KARTARO_REPO/.env\" . && npm ci"));
        let setup_timeout_input = cx.new(|cx| InputState::new(window, cx).placeholder("600"));
        let instructions_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 12)
                .placeholder("For example: Write the docs in English. Run make check before you finish.")
        });
        let workflow_form = settings::WorkflowForm::new(window, cx);
        let title_input =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).submit_on_enter(true).placeholder("Title"));
        let tags_input = cx.new(|cx| InputState::new(window, cx).placeholder("Comma separated"));
        let card_picker = AgentPicker::with_team(AgentMenu::OrEmpty("By the workflow"), window, cx);
        cx.subscribe_in(&card_picker, window, |this, _, AgentPicked(choice), _, cx| {
            let choice = (!choice.agent.is_empty() || choice.member.is_some()).then(|| choice.clone());
            this.update_selected(TaskUpdate { agent: Some(choice), ..Default::default() }, cx);
        })
        .detach();
        let reviewer_picker = ReviewerPicker::new(cx, "reviewer-card");
        cx.subscribe_in(&reviewer_picker, window, |this, _, ReviewersPicked(choice), _, cx| {
            this.update_selected(TaskUpdate { reviewers: Some(choice.clone()), ..Default::default() }, cx);
        })
        .detach();
        let plan_reviewer_picker = ReviewerPicker::new(cx, "reviewer-plan-card");
        cx.subscribe_in(&plan_reviewer_picker, window, |this, _, ReviewersPicked(choice), _, cx| {
            this.set_draft_card_reviewers(choice.clone(), cx);
        })
        .detach();
        let new_reviewer_picker = ReviewerPicker::new(cx, "reviewer-new-card");
        cx.subscribe_in(&new_reviewer_picker, window, |this, _, ReviewersPicked(choice), _, cx| {
            if let Some(n) = &mut this.new_card {
                n.reviewers = choice.clone();
                n.error = None;
            }
            cx.notify();
        })
        .detach();
        let plan_final_reviewer_picker = ReviewerPicker::new(cx, "reviewer-plan-final");
        cx.subscribe_in(&plan_final_reviewer_picker, window, |this, _, ReviewersPicked(choice), _, cx| {
            this.set_plan_final_reviewers(choice.clone(), cx);
        })
        .detach();
        let custom_models_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example gpt-6, opus"));
        let waits_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example api#3, api#7"));
        let parent_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example api#3"));
        let description =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 14).placeholder("Add a description…"));
        let reply = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Leave a comment…"));
        let comment_edit = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Edit comment…"));
        let selection_tag_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example backend"));
        let step_input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a step"));
        let code_note = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Leave a line note…"));

        let mut subs = vec![
            cx.subscribe_in(&search, window, |this, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => {
                    this.update_suggestions(cx);
                    this.reload(cx);
                }
                InputEvent::Focus => this.update_suggestions(cx),
                InputEvent::Blur => this.clear_suggestions(cx),
                _ => {}
            }),
            cx.subscribe_in(&log_search, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    this.watch_log(cx);
                }
            }),
            cx.subscribe_in(&archive_search, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    this.reload_board(cx);
                }
            }),
            cx.subscribe_in(&plan_search, window, |_, _, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&project_search, window, |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.open_first_found(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&group_name_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_group(window, cx);
                }
            }),
            cx.subscribe_in(&delete_key_input, window, |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.delete_project_now(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&project_name_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    // The Settings dialog stays open. The rename dialog closes.
                    if this.settings_open {
                        this.save_project_name(cx);
                    } else {
                        this.save_renamed_project(window, cx);
                    }
                }
            }),
            cx.subscribe_in(&my_tasks_input, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_my_tasks_query(cx);
                }
            }),
            cx.subscribe_in(&terminal_font_input, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_terminal_prefs(cx);
                }
            }),
            cx.subscribe_in(&terminal_idle_input, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_terminal_prefs(cx);
                }
            }),
            cx.subscribe_in(&alert_command_input, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_alert_command(cx);
                }
            }),
            cx.subscribe_in(&telegram_token_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.connect_telegram(window, cx);
                }
            }),
            cx.subscribe_in(&slack_webhook_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.connect_slack_webhook(window, cx);
                }
            }),
            cx.subscribe_in(&slack_token_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.connect_slack_bot(window, cx);
                }
            }),
            cx.subscribe_in(&slack_search_input, window, |_, _, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&ntfy_server_input, window, |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.connect_ntfy(window, cx),
                // The warning of http:// follows the text.
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.subscribe_in(&ntfy_topic_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.connect_ntfy(window, cx);
                }
            }),
            cx.subscribe_in(&ntfy_token_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.connect_ntfy(window, cx);
                }
            }),
            cx.subscribe_in(&alert_delay_input, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_alert_delay(cx);
                }
            }),
            cx.subscribe_in(&code_font_input, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_code_font_size(cx);
                }
            }),
            cx.subscribe_in(&step_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.add_step(window, cx);
                }
            }),
            // The conversation on the screen is seen when the window is active.
            cx.observe_window_activation(window, |this, window, cx| {
                this.window_active = window.is_window_active();
                this.see_chat(cx);
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.theme == ThemeChoice::System {
                    theme::apply(ThemeChoice::System, Some(window), cx);
                }
            }),
        ];
        subs.push(cx.subscribe_in(&title_input, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = ev {
                this.submit_card(window, cx);
            }
        }));
        for input in [&tags_input, &waits_input, &parent_input] {
            subs.push(cx.subscribe_in(input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.submit_card(window, cx);
                }
            }));
        }
        crate::mark("inputs");

        // Complete the filter suggestions before the input handles the keys.
        let weak = cx.weak_entity();
        subs.push(cx.intercept_keystrokes(move |event, window, cx| {
            let Some(key) = autocomplete_key(&event.keystroke) else { return };
            let Some(this) = weak.upgrade() else { return };
            if this.update(cx, |app, cx| app.on_autocomplete_key(key, window, cx)) {
                cx.stop_propagation();
            }
        }));

        // A key in the main window is a use of the board.
        let (weak_away, own) = (cx.weak_entity(), window.window_handle());
        subs.push(cx.intercept_keystrokes(move |_, window, cx| {
            if window.window_handle() == own {
                let _ = weak_away.update(cx, |app, cx| app.board_used(cx));
            }
        }));

        // Take the next keys while the Quick add shortcut field waits for them.
        let weak_shortcut = cx.weak_entity();
        subs.push(cx.intercept_keystrokes(move |event, window, cx| {
            // Each board window has this function. Only the window with the key uses it.
            if window.window_handle() != own {
                return;
            }
            let Some(this) = weak_shortcut.upgrade() else { return };
            if this.update(cx, |app, cx| app.on_shortcut_key(&event.keystroke, cx)) {
                cx.stop_propagation();
            }
        }));

        let (config, config_error) = match config {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(e)),
        };
        let theme = opts.theme.unwrap_or(config.gui.theme);
        my_tasks_input.update(cx, |s, cx| s.set_value(config.gui.my_tasks_query.clone(), window, cx));
        let quick_add_shortcut = config.gui.quick_add_shortcut();
        theme::apply(theme, Some(window), cx);
        theme::set_zoom(config.gui.zoom(), config.gui.code_font_size(), cx);
        set_terminal_prefs(&config.gui, cx);
        crate::mark("theme");

        let (main, extra_place) = extra.map(|e| (e.main, e.place)).unzip();
        let mut app = KartaroApp {
            svc,
            main,
            window_title: String::new(),
            projects: Vec::new(),
            agent_names: Vec::new(),
            archived_projects: Vec::new(),
            settings_open: false,
            scope: None,
            narrow: false,
            group_by: GroupBy::None,
            columns: vec![Vec::new(); Status::ALL.len()],
            cursor: (1, 0),
            detail: None,
            new_card: None,
            dialog_seq: 0,
            task_focus: cx.focus_handle(),
            detail_baseline: None,
            code: None,
            code_seq: 0,
            code_hidden: false,
            detail_tab: terminals::DetailTab::Code,
            viewed: HashSet::new(),
            code_files_hidden: false,
            code_note,
            discard: None,
            discard_focus: cx.focus_handle(),
            message: None,
            message_id: 0,
            data_version: 0,
            cursor_seq: 0,
            board_seq: None,
            activity_seq: None,
            board_focus: cx.focus_handle(),
            board_scroll: ScrollHandle::new(),
            scrolls: (0..Status::ALL.len()).map(|_| UniformListScrollHandle::new()).collect(),
            lanes: vec![Vec::new(); Status::ALL.len()],
            lane_scrolls: Self::new_lane_scrolls(),
            search,
            project_name_input,
            my_tasks_input,
            wip_limit_input,
            check_form: settings::CheckForm::default(),
            setup_command_input,
            setup_timeout_input,
            instructions_input,
            workflow_form,
            board_runs: HashMap::new(),
            agents_view: Default::default(),
            overview: Default::default(),
            run_waiting: HashMap::new(),
            queue_order: Vec::new(),
            next_cards: HashSet::new(),
            quiet_runs: HashMap::new(),
            conflicts: HashMap::new(),
            review_branches: HashMap::new(),
            agent_approvals: HashMap::new(),
            review_progress: HashMap::new(),
            other_runs: Vec::new(),
            merge_form: None,
            merge_branches_form: None,
            revert_form: None,
            request_form: None,
            issues_form: None,
            server_form: settings::ServerForm::new(window, cx),
            request_projects: HashMap::new(),
            requests: HashMap::new(),
            sending_requests: HashSet::new(),
            reverting: HashSet::new(),
            revertable: false,
            queue_form: None,
            away: Default::default(),
            merge_queue: Vec::new(),
            memory_form: memory::MemoryForm::new(window, cx),
            team: team::TeamView::new(window, cx),
            sandbox_form: settings::SandboxForm::new(window, cx),
            plans: Vec::new(),
            plan_revisions: None,
            plan_asks: HashMap::new(),
            goal_form: None,
            plan_page: None,
            guide: Default::default(),
            project_plans: Vec::new(),
            approved_plans: Vec::new(),
            plan_changes: Default::default(),
            plan_change_requests: Default::default(),
            plan_change_refusals: Default::default(),
            plan_change_errors: Default::default(),
            plan_change_blocked: Default::default(),
            plan_diff_scroll: Default::default(),
            plan_updating: None,
            plan_timelines: Default::default(),
            plans_view: None,
            last_pages: HashMap::new(),
            plans_roadmap: false,
            plan_graph: Default::default(),
            plan_zoom: Default::default(),
            card_line: None,
            card_zoom: Default::default(),
            roadmap_zoom: Default::default(),
            expanded_plans: Default::default(),
            archived_plans_open: false,
            archive_confirm: None,
            plan_finishing: Vec::new(),
            schedules: Default::default(),
            schedule_form: None,
            costs: Default::default(),
            chats: Default::default(),
            coordinator: coordinator::CoordinatorView::new(window, cx),
            held: Default::default(),
            held_merges: HashSet::new(),
            window_active: window.is_window_active(),
            card_costs: HashMap::new(),
            alerts: Default::default(),
            failed_runs: None,
            title_input,
            tags_input,
            members: Vec::new(),
            reviewing: HashSet::new(),
            card_picker,
            reviewer_picker,
            plan_reviewer_picker,
            new_reviewer_picker,
            plan_final_reviewer_picker,
            current_workflow: None,
            detail_reviewers: None,
            agent_lists: HashMap::new(),
            default_pickers: Vec::new(),
            custom_models_input,
            detail_agent: false,
            waits_input,
            parent_input,
            description,
            reply,
            comment_edit,
            answer_form: None,
            inbox: Vec::new(),
            inbox_forms: Vec::new(),
            inbox_expanded: Default::default(),
            waiting_counts: Vec::new(),
            palette: None,
            project_form: None,
            project_folder: None,
            folder_git: Default::default(),
            project_error: None,
            project_mode: None,
            project_skip: false,
            stalled: None,
            key_suggestion: String::new(),
            project_subs: Vec::new(),
            editing_comment: None,
            desc_preview: false,
            undo_stack: VecDeque::new(),
            batch: None,
            next_batch: 1,
            selection: Vec::new(),
            selection_tag_input,
            suggestions: None,
            step_input,
            steps: Vec::new(),
            current: None,
            last_project: None,
            switcher_open: false,
            attention: HashMap::new(),
            inbox_count: 0,
            my_tasks_count: 0,
            view_counts: Vec::new(),
            view_edit: None,
            project_search,
            group_edit: None,
            group_name_input,
            delete_project: None,
            project_confirm: None,
            delete_key_input,
            view_name_input,
            view_query_input,
            doing_count: 0,
            unread: HashSet::new(),
            activity: Vec::new(),
            activity_open: false,
            activity_filter: activity::ActivityFilter::All,
            shortcut_recording: false,
            column_action: None,
            project_edit_key: None,
            settings_page: settings::SettingsPage::General,
            storage: settings::StorageView::default(),
            log: settings::LogView::new(log_search),
            settings_return: false,
            terminal_font_input,
            terminal_idle_input,
            code_font_input,
            alert_command_input,
            alert_delay_input,
            telegram_token_input,
            telegram: Default::default(),
            slack_webhook_input,
            slack_token_input,
            slack_search_input,
            slack: Default::default(),
            ntfy_server_input,
            ntfy_topic_input,
            ntfy_token_input,
            ntfy: Default::default(),
            alert_testing: false,
            alert_last: Vec::new(),
            secrets: Default::default(),
            integration_open: None,
            git_logins: None,
            prompt_inputs: Vec::new(),
            default_prompt_inputs: Vec::new(),
            command_inputs: Vec::new(),
            custom_agent_input,
            floating: None,
            open_collapsed: HashSet::new(),
            review_total: 0,
            review_scroll: gpui::ScrollHandle::new(),
            detail_code_tab: false,
            show_properties: false,
            archive_search,
            plan_search,
            plan_search_project: 0,
            archived_total: 0,
            filter_total: 0,
            agents: Vec::new(),
            menu_cards: Vec::new(),
            sound_state: None,
            celebration_start: None,
            config,
            theme,
            started,
            bench_scroll,
            bench_poll,
            bench: None,
            terminals: Vec::new(),
            terminal_open: None,
            talks: Vec::new(),
            git_work: 0,
            terminal_rename: None,
            terminal_name_input,
            quit_asked: std::rc::Weak::new(),
            leaving: false,
            terminal_tasks: HashMap::new(),
            _subs: subs,
        };
        if let Some(e) = config_error {
            app.error(e, cx);
        }
        if let Some(flow) = app.main_app().map(|main| main.read(cx).flow()) {
            app.take_flow(flow);
        }
        app.svc.prune_events().or_log("events.prune");
        app.data_version = app.svc.data_version().or_log("read.data_version").unwrap_or(0);
        app.cursor_seq = app.svc.last_seq().or_log("read.last_seq").unwrap_or(0);
        if let Some(key) = &opts.project {
            app.scope = app.projects_by_key(key, cx);
        }
        let projects = app.svc.list_projects().or_log("read.list_projects");
        // The last project opens. `--project` and `--open` win over it.
        if opts.project.is_none()
            && opts.open.is_none()
            && let Some(id) =
                projects.as_deref().and_then(|p| navigation::last_project(app.config.gui.last_view.as_deref(), p))
        {
            app.set_scope(Scope::Project(id));
        }
        let projects = projects.map(|p| p.len());
        let archived = app.svc.list_archived_projects().or_log("read.archived_projects").map(|p| p.len());
        if let (Some(projects), Some(archived)) = (projects, archived)
            && !app.is_extra()
            && guide::opens_by_itself(projects + archived)
        {
            app.config.gui.guide_open = Some(true);
            app.save_config(cx);
            app.set_scope(Scope::Guide);
        }
        match &extra_place {
            Some(place) => app.restore_place(place, cx),
            None => app.reload(cx),
        }
        // The menu bar is made after the first frame, so that it does not delay the first frame.
        // `reload` makes the menu again each time that the cards change.
        let this = cx.weak_entity();
        if !app.is_extra() {
            window.on_next_frame(move |window, cx| {
                crate::menubar::init(this.clone(), window.window_handle(), cx);
                if let Some(app) = this.upgrade() {
                    app.update(cx, |app, cx| app.update_menubar(cx));
                }
            });
        }
        if let Some(text) = opts.filter.as_deref() {
            app.search.update(cx, |s, cx| s.set_value(text, window, cx));
            app.reload(cx);
        }
        for reference in &opts.select {
            if let Some(t) = app.columns.iter().flatten().find(|t| t.reference == *reference) {
                app.selection.push(t.id);
            }
        }
        if let Some(group) = opts.group.as_deref() {
            let value = match group {
                "priority" => GroupBy::Priority,
                "owner" => GroupBy::Owner,
                "tag" => GroupBy::Tag,
                _ => GroupBy::None,
            };
            app.set_group_by(value, cx);
        }
        crate::mark("reload");
        app.reset_sound_state();
        // The main window has the time of the last use and the digest.
        if !app.is_extra() {
            app.start_away(opts.screenshot.is_none() && !bench_scroll && !bench_poll, cx);
        }
        if opts.activity {
            app.activity_open = true;
        }
        app.board_focus.focus(window, cx);
        let all_projects = opts.project.is_none();
        let second = matches!(opts.open.as_deref(), Some("quick-add" | "new-window"));
        let agents = opts.open.as_deref() == Some("agents");
        if let Some(target) = opts.open {
            // The dialogs need the window root, so open them after the first frame.
            cx.defer_in(window, move |this, window, cx| match target.as_str() {
                "settings" => this.open_settings(window, cx),
                "settings-agents" => this.open_settings_agents(window, cx),
                "settings-storage" => {
                    this.settings_page = settings::SettingsPage::Storage;
                    this.open_settings(window, cx);
                }
                "settings-integrations" => {
                    this.settings_page = settings::SettingsPage::Integrations;
                    this.integration_open = Some(kartaro_core::config::Destination::Command);
                    this.open_settings(window, cx);
                }
                "settings-log" => {
                    this.settings_page = settings::SettingsPage::Log;
                    this.open_settings(window, cx);
                }
                "project" | "workflow" | "budget" | "git-server" | "sandbox" => {
                    if let Some(key) = this.projects.first().map(|p| p.key.clone()) {
                        this.open_project_settings(&key, window, cx);
                        this.settings_page = match target.as_str() {
                            "project" => settings::SettingsPage::Project,
                            "budget" => settings::SettingsPage::Budget,
                            "git-server" => settings::SettingsPage::Server,
                            "sandbox" => settings::SettingsPage::Sandbox,
                            _ => settings::SettingsPage::Workflow,
                        };
                    }
                }
                "team" | "team-member" | "team-new" | "team-archive" | "team-memory-empty" | "team-history" => {
                    // The first member has notes, the second one has none.
                    let key = this.project().map(|p| p.key.clone());
                    let team = key.and_then(|key| this.svc.team(&key).ok()).unwrap_or_default();
                    let member = team.get(usize::from(target == "team-memory-empty")).map(|m| m.id);
                    this.show_team(member.filter(|_| !["team", "team-new"].contains(&target.as_str())), window, cx);
                    match target.as_str() {
                        "team-new" => this.edit_member(None, window, cx),
                        "team-history" => this.show_member_history(),
                        "team-archive" => {
                            if let Some(id) = member {
                                this.ask_archive_member(id, window, cx);
                            }
                        }
                        _ => {}
                    }
                }
                "plan" => {
                    if let Some(key) = this.projects.first().map(|p| p.key.clone()) {
                        this.open_plan_goal(&key, window, cx);
                    }
                }
                "merge-branches" => this.open_merge_branches(window, cx),
                "issues" => {
                    if let Some(key) = this.projects.first().map(|p| p.key.clone()) {
                        this.open_issues(&key, window, cx);
                    }
                }
                // The pull request of the first card in review that has a branch.
                "request" => {
                    if let Some(id) = this.review_branches.keys().min().copied() {
                        this.open_request(kartaro_core::RequestOf::Card(id), window, cx);
                    }
                }
                "schedules" => this.show_schedules(cx),
                "costs" => this.show_costs(cx),
                "chats" => this.show_chats(None, window, cx),
                // The last conversation of the project.
                "chat" => {
                    let key = this.project().map(|p| p.key.clone());
                    let last = key.and_then(|key| this.svc.chats(&key).ok()?.first().map(|s| s.id));
                    this.show_chats(last, window, cx);
                }
                "coordinator" | "coordinator-memory" | "coordinator-decisions" => {
                    this.show_coordinator(window, cx);
                    this.set_coordinator_tab(match target.as_str() {
                        "coordinator-memory" => coordinator::CoordinatorTab::Memory,
                        "coordinator-decisions" => coordinator::CoordinatorTab::Decisions,
                        _ => coordinator::CoordinatorTab::Conversation,
                    });
                }
                "coordinator-start" => {
                    if let Some(key) = this.projects.first().map(|p| p.key.clone()) {
                        this.open_coordinator_start(&key, window, cx);
                    }
                }
                "plans" => this.show_plans(None, cx),
                "schedules-month" => {
                    this.show_schedules(cx);
                    this.set_schedule_view(schedules::View::Month, cx);
                }
                "schedules-week" => {
                    this.show_schedules(cx);
                    this.set_schedule_view(schedules::View::Week, cx);
                }
                "schedule" => this.open_schedule(None, None, window, cx),
                "new-project" => this.show_project_form(window, cx),
                "new-card" => this.open_new_card(Status::Todo, None, window, cx),
                "help" => this.open_help(window, cx),
                "palette" => this.open_palette("", window, cx),
                "terminal" => this.new_terminal(window, cx),
                // The first open ACP conversation.
                "talk" => {
                    if let Some(id) = this.talks.first().map(|t| t.read(cx).id) {
                        this.show_terminal(id, window, cx);
                    }
                }
                // The same, with the menu of the commands or of the files open.
                "talk-commands" | "talk-files" => {
                    if let Some(talk) = this.talks.first().cloned() {
                        let draft = if target == "talk-files" { "@" } else { "/" };
                        talk.update(cx, |t, _| t.set_draft(draft));
                        this.show_talk(&talk, window, cx);
                    }
                }
                // `<task>@<path>` opens the task and shows the image `path` of its code round large.
                value if value.contains('@') => {
                    let (reference, path) = value.split_once('@').expect("the value has '@'");
                    let _ = this.open_reference(reference, window, cx);
                    if !this.show_code_image(path, cx) {
                        eprintln!("kartaro: no image {path} in the code round of {reference}");
                    }
                }
                "quick-add" => {
                    let app = cx.entity().downgrade();
                    quick_add::open(app, cx);
                }
                "new-window" => this.open_board_window(this.place(), window, cx),
                "my-tasks" | "waiting" | "review" | "agents" => {
                    // Without `--project`, the view is of all the projects.
                    if all_projects {
                        this.current = None;
                    }
                    this.open_view(
                        match target.as_str() {
                            "my-tasks" => Scope::MyTasks,
                            "waiting" => Scope::Inbox,
                            "review" => Scope::Review,
                            _ => Scope::Agents,
                        },
                        cx,
                    );
                }
                "guide" => this.open_view(Scope::Guide, cx),
                "overview" => this.open_all_projects(cx),
                "switcher" => this.open_switcher(window, cx),
                "plan-page" | "plan-page-graph" | "plan-page-review" | "plan-page-options" | "plan-page-agent" => {
                    if let Some(key) = this.projects.first().map(|p| p.key.clone())
                        && let Some(plan) = this
                            .plans
                            .iter()
                            .filter(|p| p.project == key)
                            .find(|p| p.state == kartaro_core::PlanState::Ready)
                            .or_else(|| this.plans.iter().find(|p| p.project == key))
                    {
                        let tab = match target.as_str() {
                            "plan-page-review" => plan::PlanTab::Review,
                            "plan-page-options" => plan::PlanTab::Options,
                            "plan-page-agent" => plan::PlanTab::Agent,
                            _ => plan::PlanTab::Card,
                        };
                        this.open_plan(plan.id, tab, window, cx);
                        if target == "plan-page-graph" {
                            this.select_draft_mode(plan::DraftMode::Graph, cx);
                        }
                    }
                }
                "plan-progress" | "plan-timeline" | "plan-graph" => {
                    // A plan with a proposal has its own target, `plan-change`.
                    let in_progress = |p: &kartaro_core::PlanProgress| {
                        p.plan.state == kartaro_core::PlanState::Approved
                            && !p.plan.archived
                            && !p.finished()
                            && !this.plan_changes.contains_key(&p.plan.id)
                    };
                    if let Some(plan) = this.project_plans.iter().find(|p| in_progress(p)) {
                        this.show_plans(Some(plan.plan.id), cx);
                        let mode = match target.as_str() {
                            "plan-timeline" => plan::PlansMode::Timeline,
                            "plan-graph" => plan::PlansMode::Graph,
                            _ => plan::PlansMode::Stages,
                        };
                        this.show_plan_mode(mode, cx);
                    }
                }
                "plan-change" | "plan-change-request" | "plan-change-working" | "plan-change-error" => {
                    let pending: Vec<i64> = this.plan_changes.keys().copied().collect();
                    let plan_id = match target.as_str() {
                        "plan-change-working" => this
                            .approved_plans
                            .iter()
                            .find(|p| {
                                this.plan_change_requests.get(&p.id).is_some_and(|r| {
                                    matches!(
                                        r.state,
                                        kartaro_core::PlanChangeRequestState::Queued
                                            | kartaro_core::PlanChangeRequestState::Starting
                                            | kartaro_core::PlanChangeRequestState::Running
                                    )
                                })
                            })
                            .map(|p| p.id),
                        "plan-change-error" => pending.iter().max().copied(),
                        "plan-change-request" => this
                            .approved_plans
                            .iter()
                            .find(|p| {
                                !this.plan_changes.contains_key(&p.id) && !this.plan_change_requests.contains_key(&p.id)
                            })
                            .map(|p| p.id),
                        _ => pending.iter().min().copied(),
                    };
                    if let Some(id) = plan_id {
                        if let Some(plan) = this.approved_plans.iter().find(|p| p.id == id).cloned()
                            && this.project().map(|p| p.key.as_str()) != Some(plan.project.as_str())
                            && let Some(project) = this.projects.iter().find(|p| p.key == plan.project)
                        {
                            let project_id = project.id;
                            this.open_project(project_id, window, cx);
                        }
                        this.show_plans(Some(id), cx);
                        match target.as_str() {
                            "plan-change-request" => this.open_plan_change_request(id, None, window, cx),
                            "plan-change-error" => {
                                if let Some(change) = this.plan_changes.get(&id).cloned() {
                                    this.answer_plan_change(id, change.revision, "Approved.", true, cx);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "plans-timeline" => {
                    this.show_plans(None, cx);
                    this.plans_roadmap = true;
                    let first = kartaro_core::timeline::roadmap(&this.project_plans, &this.plan_timelines)
                        .first()
                        .map(|(p, _)| p.plan.id);
                    if let Some(id) = first {
                        this.toggle_roadmap_plan(id, cx);
                    }
                }
                // The revert dialog of the first plan that can revert.
                "plan-revert" => {
                    if let Some(id) = this.project_plans.iter().find(|p| p.revertable).map(|p| p.plan.id) {
                        this.show_plans(Some(id), cx);
                        this.open_plan_revert(id, window, cx);
                    }
                }
                reference => {
                    let _ = this.open_reference(reference, window, cx);
                }
            });
        }
        let (changes, run_changes) = watch_database();
        // The Agents view reads the output of the agents from files. This starts no agent.
        app.start_agent_output(cx);
        // The menus and the empty state show the installed CLIs.
        app.refresh_agents(cx);
        // A screenshot or a benchmark starts no agent.
        if !app.is_extra() && opts.screenshot.is_none() && !bench_scroll && !bench_poll {
            app.start_dispatcher(run_changes, cx);
            app.fail_stopped_plans(cx);
            app.start_storage_check(cx);
        }
        if let Some(path) = opts.screenshot {
            // Wait for a few frames, so the window shows the final layout.
            cx.spawn_in(window, async move |this, cx| {
                // The Agents view reads the output of the agents after one second.
                let millis = if agents { 1300 } else { 800 };
                cx.background_executor().timer(Duration::from_millis(millis)).await;
                let _ = this.update_in(cx, |_, window, cx| {
                    // "quick-add" and "new-window" open a second window. The capture takes it, not the board.
                    let other =
                        second.then(|| cx.windows().into_iter().find(|w| *w != window.window_handle())).flatten();
                    let result = match other {
                        Some(handle) => handle.update(cx, |_, window, _| save_screenshot(window, &path)).flatten(),
                        None => save_screenshot(window, &path),
                    };
                    match result {
                        Ok(()) => println!("saved {}", path.display()),
                        Err(e) => eprintln!("kartaro: screenshot failed: {e}"),
                    }
                    cx.quit();
                });
            })
            .detach();
        }

        // `data_version` changes only when another connection (an agent, the CLI) commits.
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.poll(cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(POLL).await;
            }
        })
        .detach();

        // The time of work on the cards in Doing changes with no write. So does the calendar.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let tick = this.update(cx, |this, cx| {
                    let calendar = this.tick_calendar();
                    if calendar || this.columns.iter().flatten().any(|t| t.status == Status::Doing) {
                        cx.notify();
                    }
                });
                if tick.is_err() {
                    break;
                }
            }
        })
        .detach();

        // The rest is the work of the process. The main window does it.
        if app.is_extra() {
            return app;
        }

        // The main window can change, so these loops look for it each time.
        // Receive requests from the Unix socket, for example `open api#12` or `focus`.
        let (order_tx, order_rx) = async_channel::unbounded::<crate::socket::Request>();
        crate::socket::listen(order_tx);
        cx.spawn(async move |_, cx| {
            while let Ok(request) = order_rx.recv().await {
                match request {
                    crate::socket::Request::Open(reference, reply) => {
                        // The reply is `ok` or the error text. The CLI shows it.
                        let result = cx.update(|cx| {
                            crate::menubar::show(cx);
                            let main = windows::main_board(cx).ok_or("the board is closed")?;
                            main.window
                                .update(cx, |_, window, cx| {
                                    main.app
                                        .update(cx, |app, cx| app.open_reference(&reference, window, cx))
                                        .unwrap_or_else(|_| Err("the board is closed".into()))
                                })
                                .unwrap_or_else(|_| Err("the board window is closed".into()))
                        });
                        let _ = reply.send(result.err().unwrap_or_else(|| "ok".into()));
                    }
                    crate::socket::Request::Show(reply) => {
                        // A second GUI started: this GUI comes to the front.
                        cx.update(crate::menubar::show);
                        let _ = reply.send("ok".into());
                    }
                    crate::socket::Request::Focus(reply) => {
                        let reference = cx.update(|cx| {
                            let main = windows::main_board(cx)?;
                            let active =
                                main.window.update(cx, |_, window, cx| window.has_active_dialog(cx)).unwrap_or(false);
                            if !active {
                                return None;
                            }
                            let app = main.app.upgrade()?;
                            app.read(cx).detail.as_ref().map(|d| d.task.reference.clone())
                        });
                        let _ = reply.send(reference.unwrap_or_default());
                    }
                }
            }
        })
        .detach();

        // The global shortcut opens the Quick add window.
        let quick_rx = crate::menubar::quick_add_channel(quick_add_shortcut.as_deref());
        cx.on_keyboard_layout_change(move |cx| {
            if let Some(view) = windows::main_board(cx).and_then(|main| main.app.upgrade()) {
                let shortcut = view.read(cx).config.gui.quick_add_shortcut();
                if !crate::menubar::set_quick_add(shortcut.as_deref()) {
                    journal::warn("shortcut", "", "cannot set the shortcut of Quick add");
                }
            }
        })
        .detach();
        cx.spawn(async move |_, cx| {
            while quick_rx.recv().await.is_ok() {
                cx.update(|cx| {
                    if let Some(main) = windows::main_board(cx) {
                        crate::app::quick_add::open(main.app, cx);
                    }
                });
            }
        })
        .detach();
        app
    }
}

/// Waits for the changes of the database on its own thread (A-24), so an idle board does not wake the
/// main thread. Each receiver gets one message for a change and for each `HEARTBEAT`.
pub(super) fn watch_database() -> (async_channel::Receiver<()>, async_channel::Receiver<()>) {
    let ((board, board_rx), (runs, runs_rx)) = (async_channel::bounded(1), async_channel::bounded(1));
    std::thread::spawn(move || {
        let mut open: Option<(Service, kartaro_core::watch::Watch)> = None;
        let mut version = -1;
        // The dispatcher lives longer than the window that started it.
        while !(board.is_closed() && runs.is_closed()) {
            if open.is_none() {
                open = Service::open(&db::default_db_path()).or_log("watch.open").map(|svc| {
                    let watch = svc.watch();
                    (svc, watch)
                });
            }
            let seen = open
                .as_mut()
                .and_then(|(svc, watch)| svc.wait_change(watch, version, Some(HEARTBEAT)).or_log("watch.wait"));
            match seen {
                Some(seen) => version = seen,
                // The next turn opens the database again.
                None => {
                    open = None;
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            // A full channel has a message that the receiver did not read yet.
            let _ = board.try_send(());
            let _ = runs.try_send(());
        }
    });
    (board_rx, runs_rx)
}

/// Saves a PNG of the window. Builds without the `screenshot` feature return an error.
fn save_screenshot(window: &Window, path: &Path) -> anyhow::Result<()> {
    #[cfg(feature = "screenshot")]
    {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        // platform-check: allow. Screenshots are for development only.
        #[cfg(not(target_os = "linux"))]
        window.render_to_image()?.save(path)?;
        // platform-check: allow. Screenshots are for development only.
        #[cfg(target_os = "linux")]
        crate::x11_shot::save(window, path)?;
        Ok(())
    }
    #[cfg(not(feature = "screenshot"))]
    {
        let _ = (window, path);
        anyhow::bail!("this build has no screenshot support; build with `--features screenshot` (make shot)")
    }
}

/// cmd-shift-s: saves a PNG to `screenshots/` in the current directory and shows a notification.
pub(super) fn screenshot_to_folder(window: &Window) {
    let path = Path::new("screenshots").join(format!("kartaro-{}.png", now()));
    match save_screenshot(window, &path) {
        Ok(()) => notify::send("Screenshot saved".into(), path.display().to_string()),
        Err(e) => notify::send("Screenshot failed".into(), e.to_string()),
    }
}
