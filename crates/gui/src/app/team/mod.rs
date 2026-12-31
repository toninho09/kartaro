//! The page "Team" of a project: the members, their work, their cost and their memory.
//! `member.rs` has the page of one member, `form.rs` its form and `memory.rs` its notes.
//! Doc: docs/gui/agents/team.md

mod form;
mod member;
mod memory;

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::schedule::local_zone;
use kartaro_core::{AgentQuality, Member, MemberWorks, Spent, now, usage};

use super::costs::{RANGES, clickable, group};
use super::dialogs::PendingDiscard;
use super::workflow::run_icon;
use super::{KartaroApp, Scope};
use crate::theme;
use crate::theme::px;
use form::MemberForm;
use memory::MemberMemory;
pub(super) use memory::who;

/// The number of works in "Recent work".
const RECENT: usize = 20;

pub(super) struct TeamView {
    /// The project whose page is open.
    open: Option<i64>,
    /// The project of the fields. A text that is not saved stays when the program leaves the page.
    project: Option<i64>,
    /// The member whose page is open.
    member: Option<i64>,
    /// The index in `RANGES`.
    range: usize,
    members: Vec<Member>,
    archived: Vec<Member>,
    show_archived: bool,
    works: HashMap<i64, MemberWorks>,
    costs: HashMap<i64, Spent>,
    quality: HashMap<i64, AgentQuality>,
    notes: HashMap<i64, usize>,
    form: MemberForm,
    memory: MemberMemory,
}

impl TeamView {
    pub(super) fn new(window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        Self {
            open: None,
            project: None,
            member: None,
            range: 1,
            members: Vec::new(),
            archived: Vec::new(),
            show_archived: false,
            works: HashMap::new(),
            costs: HashMap::new(),
            quality: HashMap::new(),
            notes: HashMap::new(),
            form: MemberForm::new(window, cx),
            memory: MemberMemory::new(window, cx),
        }
    }

    /// The member `id` of the project, also an archived one.
    fn find(&self, id: i64) -> Option<&Member> {
        self.members.iter().chain(&self.archived).find(|m| m.id == id)
    }

    /// `true` when a field has a text that is not saved.
    fn has_changes(&self, cx: &gpui::App) -> bool {
        self.form.has_changes(cx) || (self.member.is_some() && self.memory.has_changes(cx))
    }

    fn clear_fields(&mut self, window: &mut Window, cx: &mut Context<KartaroApp>) {
        self.form.editing = None;
        self.memory.clear(window, cx);
    }
}

/// What `Esc` closes on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Form,
    Note,
    Member,
    Page,
}

fn level(form: bool, note: bool, member: bool) -> Level {
    match (form, note, member) {
        (true, ..) => Level::Form,
        (_, true, _) => Level::Note,
        (.., true) => Level::Member,
        _ => Level::Page,
    }
}

impl KartaroApp {
    pub(super) fn team_open(&self) -> bool {
        self.team.open.is_some_and(|id| self.scope == Some(Scope::Project(id)))
    }

    /// The member whose page is open.
    pub(super) fn team_member(&self) -> Option<i64> {
        self.team.member
    }

    /// Shows the page with the member `member`, or with the list.
    pub(super) fn show_team(&mut self, member: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project().map(|p| p.id) else { return };
        self.show_own_board(cx);
        self.plans_view = None;
        self.leave_schedules();
        self.leave_costs();
        self.leave_chats();
        // The user did not discard these texts: something else closed the page.
        let keep = self.team.project == Some(project)
            && self.team.has_changes(cx)
            && (member.is_none() || member == self.team.member);
        if !keep {
            self.team.clear_fields(window, cx);
            self.team.member = member;
            self.team.show_archived = false;
            self.team.memory.show_history = false;
        }
        self.team.open = Some(project);
        self.team.project = Some(project);
        // The board and its selection are not on the screen.
        self.selection.clear();
        self.reload_team();
        cx.notify();
    }

    pub(super) fn leave_team(&mut self) {
        self.team.open = None;
    }

    /// Reads the team while the page is open. The fields keep the text of the human.
    pub(super) fn reload_team(&mut self) {
        if !self.team_open() {
            return;
        }
        let Some(key) = self.project().map(|p| p.key.clone()) else { return };
        let since = RANGES[self.team.range].1.map(|days| usage::since_days(days, now(), &local_zone()));
        let team = &mut self.team;
        team.members = self.svc.team(&key).or_log("read.team").unwrap_or_default();
        team.archived = self.svc.archived_team(&key).or_log("read.archived_team").unwrap_or_default();
        if team.member.is_some_and(|id| team.find(id).is_none()) {
            team.member = None;
        }
        team.costs = self.svc.member_costs(&key, since).or_log("read.member_costs").unwrap_or_default();
        team.quality = self.svc.member_quality(&key, since).or_log("read.member_quality").unwrap_or_default();
        team.notes = self.svc.member_note_counts(&key).or_log("read.member_note_counts").unwrap_or_default();
        let shown = team.members.iter().map(|m| m.id).filter(|id| team.member != Some(*id));
        let reads = shown.map(|id| (id, 0)).chain(team.member.map(|id| (id, RECENT)));
        team.works = reads
            .map(|(id, limit)| (id, self.svc.member_work(id, limit).or_log("read.member_work").unwrap_or_default()))
            .collect();
        self.reload_member_memory();
    }

    /// `true` when the open page has a text that is not saved.
    pub(super) fn team_has_changes(&self, cx: &gpui::App) -> bool {
        self.team_open() && self.team.has_changes(cx)
    }

    /// Asks before `run` leaves the page with a text that is not saved. `false`: there is no such text, and
    /// the caller continues.
    pub(super) fn ask_leave_team(
        &mut self,
        run: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.team_has_changes(cx) {
            return false;
        }
        let run = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.team.clear_fields(window, cx);
            run(this, window, cx);
        };
        let effect = "The page \"Team\" has changes that are not saved.";
        self.ask_delete("Discard changes?", effect, "Discard", run, window, cx);
        true
    }

    /// Runs `run`. It asks first when a text is not saved.
    pub(super) fn leave_team_then(
        &mut self,
        run: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ask_leave_team(run.clone(), window, cx) {
            run(self, window, cx);
        }
    }

    /// Closes one level of the page: the form, the note in edit mode, the member, then the page.
    pub(super) fn team_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let team = &self.team;
        let level = level(team.form.editing.is_some(), team.memory.is_editing(), team.member.is_some());
        let step = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            match level {
                Level::Form => this.team.form.editing = None,
                Level::Note => this.team.memory.stop_edit(),
                Level::Member => this.team.member = None,
                Level::Page => this.leave_team(),
            }
            this.reload_team();
            this.focus_main(window, cx);
            cx.notify();
        };
        self.leave_team_then(step, window, cx);
    }

    /// Opens the page of a member from another place, also from a dialog or another project.
    pub(super) fn open_member(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_main(cx, move |app, window, cx| app.open_member(id, window, cx)) {
            return;
        }
        let Some(key) = self.member_of(id).map(|m| m.project.clone()) else { return };
        let Some(project) = self.projects.iter().find(|p| p.key == key).map(|p| p.id) else {
            return self.error(format!("the project {key} is not on the board"), cx);
        };
        if window.has_active_dialog(cx) {
            if self.has_unsaved_changes(cx) {
                return self.open_discard(PendingDiscard::Member(id), window, cx);
            }
            window.close_dialog(cx);
        }
        self.clear_dialog_state();
        let show = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.open_view(Scope::Project(project), cx);
            this.show_team(Some(id), window, cx);
            this.focus_main(window, cx);
        };
        self.leave_team_then(show, window, cx);
    }

    /// The page, in place of the board.
    pub(super) fn render_team(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.team_open() {
            return None;
        }
        let header = self.render_header(cx);
        let content = if let Some(id) = self.team.form.editing {
            vec![self.member_form(id.is_none(), cx)]
        } else if let Some(member) = self.team.member.and_then(|id| self.team.find(id)).cloned() {
            self.member_page(&member, cx)
        } else {
            self.team_list(cx)
        };
        let list = v_flex().w_full().max_w(px(860.)).gap_5().children(content);
        Some(
            v_flex()
                .id("team")
                .key_context("Team")
                .track_focus(&self.board_focus)
                .flex_1()
                .h_full()
                .min_w_0()
                .child(header)
                .child(
                    div()
                        .id("team-list")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .p_4()
                        .child(h_flex().w_full().justify_center().child(list)),
                )
                .into_any_element(),
        )
    }

    /// The buttons of the time range.
    fn team_ranges(&self, cx: &mut Context<Self>) -> AnyElement {
        let ranges = RANGES.iter().enumerate().map(|(i, (label, _))| {
            let button = Button::new(("team-range", i)).label(*label).xsmall();
            let button = if i == self.team.range { button.outline() } else { button.ghost() };
            button.on_click(cx.listener(move |this, _, _, cx| {
                this.team.range = i;
                this.reload_team();
                cx.notify();
            }))
        });
        h_flex().flex_none().gap_1().children(ranges).into_any_element()
    }

    fn new_member_button(&self, cx: &mut Context<Self>) -> Button {
        let new = Button::new("member-new").label("New member").icon(IconName::Plus).primary().small();
        new.on_click(cx.listener(|this, _, window, cx| this.edit_member(None, window, cx)))
    }

    /// The cards of the active members, then the archived ones.
    fn team_list(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let team = &self.team;
        let mut list = Vec::new();
        if team.members.is_empty() {
            list.push(self.empty_team(cx));
        } else {
            let top = h_flex()
                .flex_none()
                .w_full()
                .gap_3()
                .child(self.team_ranges(cx))
                .child(div().flex_1())
                .child(self.new_member_button(cx));
            list.push(top.into_any_element());
            let cards = team.members.iter().map(|m| self.member_card(m, cx));
            list.push(v_flex().flex_none().gap_3().children(cards).into_any_element());
        }
        if !team.archived.is_empty() {
            let open = team.show_archived;
            let toggle = Button::new("member-archived")
                .label(format!("Archived ({})", team.archived.len()))
                .icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.team.show_archived = !this.team.show_archived;
                    cx.notify();
                }));
            let rows: Vec<_> =
                team.archived.iter().filter(|_| open).map(|m| self.archived_row(m, cx).into_any_element()).collect();
            let rows = (!rows.is_empty()).then(|| group(rows, cx));
            let archived = v_flex().flex_none().gap_2().child(h_flex().child(toggle)).children(rows);
            list.push(archived.into_any_element());
        }
        list
    }

    /// What a team is, for a project with no active member.
    fn empty_team(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let text = "A member is an agent with a name, a guideline and a memory of its own, for this project only. \
                    Without a team, the project works with the agents as before.";
        v_flex()
            .w_full()
            .py(px(100.))
            .items_center()
            .gap_3()
            .child(Icon::new(Lucide::Users).large().text_color(muted))
            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("The project has no team"))
            .child(div().max_w(px(440.)).text_sm().text_center().text_color(muted).child(text))
            .child(self.new_member_button(cx))
            .into_any_element()
    }

    fn member_card(&self, m: &Member, cx: &mut Context<Self>) -> AnyElement {
        let id = m.id;
        let muted = cx.theme().muted_foreground;
        let line = |text: String| div().text_xs().text_color(muted).truncate().child(text);
        let current = self.team.works.get(&id).map(|w| w.current.as_slice()).unwrap_or_default();
        let work = match current {
            [] => h_flex().text_xs().text_color(muted).child("Idle"),
            [first, more @ ..] => {
                let more = if more.is_empty() { String::new() } else { format!(" and {} more", more.len()) };
                h_flex()
                    .min_w_0()
                    .gap_1p5()
                    .text_xs()
                    .child(run_icon(first.state, cx))
                    .child(div().min_w_0().truncate().child(format!("{}{more}", member::work_title(first))))
            }
        };
        let notes = match self.team.notes.get(&id).copied().unwrap_or_default() {
            1 => "1 note".to_string(),
            n => format!("{n} notes"),
        };
        let cost = self.team.costs.get(&id).and_then(Spent::cost_text);
        let theme = cx.theme();
        let card = h_flex()
            .id(("member-card", id as u64))
            .flex_none()
            .gap_3()
            .p_3()
            .items_start()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow(theme::card_shadow(cx))
            .child(super::widgets::avatar(&m.name, 28., cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(SharedString::from(m.name.clone())),
                    )
                    .when(!m.use_for.is_empty(), |d| d.child(div().text_sm().child(m.use_for.clone())))
                    .child(line(self.member_agent_text(&m.choice)))
                    .child(work.pt_1()),
            )
            .child(
                v_flex()
                    .flex_none()
                    .items_end()
                    .gap_0p5()
                    .children(cost.map(|c| div().text_sm().child(c)))
                    .child(line(notes)),
            );
        clickable(card, cx).on_click(cx.listener(move |this, _, _, cx| this.show_member(id, cx))).into_any_element()
    }

    fn archived_row(&self, m: &Member, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = m.id;
        let row = h_flex()
            .id(("member-archived-row", id as u64))
            .gap_3()
            .px_3()
            .py_2()
            .child(div().flex_1().min_w_0().text_sm().truncate().child(m.name.clone()))
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.member_agent_text(&m.choice)),
            );
        clickable(row, cx).on_click(cx.listener(move |this, _, _, cx| this.show_member(id, cx)))
    }

    /// Goes from the list to a member. The list has no text to save.
    fn show_member(&mut self, id: i64, cx: &mut Context<Self>) {
        self.team.member = Some(id);
        self.team.memory.show_history = false;
        self.reload_team();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn esc_closes_one_level() {
        assert_eq!(level(true, false, true), Level::Form);
        assert_eq!(level(true, false, false), Level::Form);
        assert_eq!(level(false, true, true), Level::Note);
        assert_eq!(level(false, false, true), Level::Member);
        assert_eq!(level(false, false, false), Level::Page);
    }
}
