//! The fields that select an agent CLI and its profile, model and effort (P-44). Settings, the
//! workflow, the card and the plan use the same fields. Each change sends `AgentPicked`.
//! A picker with a team also offers the members of the project (P-138).

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, WeakEntity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::popover::Popover;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::config::{AgentOption, Config, RunMode};
use kartaro_core::journal::OrLog;
use kartaro_core::{AgentChoice, models};

use super::KartaroApp;
use crate::theme::px;

/// The list shows this many names. The user types a part of the name to see the other ones.
const SHOWN: usize = 60;

/// The user selected something else.
pub(super) struct AgentPicked(pub AgentChoice);

/// A list of names from an agent CLI. Kartaro asks the CLI one time, and again after "Read again".
pub(super) enum AgentList {
    Loading,
    /// `exact`: the option takes no other name.
    Ready {
        names: Vec<String>,
        exact: bool,
    },
    Failed(String),
}

/// What a list has: the option, the CLI, the folder of the profiles, and the model of the efforts.
pub(super) type AgentListKey = (&'static str, String, PathBuf, String);

/// The agents that the menu shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AgentMenu {
    /// No menu: the CLI is fixed. An empty option is the choice of the CLI.
    Fixed,
    /// Only the CLIs.
    Agents,
    /// Also an empty agent with this name.
    OrEmpty(&'static str),
}

pub(super) struct AgentPicker {
    app: WeakEntity<KartaroApp>,
    menu: AgentMenu,
    pub(super) choice: AgentChoice,
    /// The menu also shows the members of the project.
    team: bool,
    /// The mode of the run, when it is known. Some CLIs take an effort in one mode only.
    mode: Option<RunMode>,
    /// The project of the profiles. `None` = the home folder.
    project: Option<String>,
    /// The folder of the profiles. `set_open` reads it, because a render runs no SQL (G-67).
    folder: PathBuf,
    open: Option<AgentOption>,
    /// The human changed the model, and the efforts of the new model are not known yet.
    check_effort: bool,
    search: Entity<InputState>,
}

impl EventEmitter<AgentPicked> for AgentPicker {}

fn value(choice: &AgentChoice, option: AgentOption) -> &String {
    match option {
        AgentOption::Profile => &choice.profile,
        AgentOption::Model => &choice.model,
        AgentOption::Effort => &choice.effort,
    }
}

fn name(option: AgentOption) -> &'static str {
    match option {
        AgentOption::Profile => "profile",
        AgentOption::Model => "model",
        AgentOption::Effort => "effort",
    }
}

/// The names that have all the words of `text`, in their order.
fn matches(names: &[String], text: &str) -> Vec<String> {
    let text = text.to_lowercase();
    let found = |n: &&String| text.split_whitespace().all(|w| n.to_lowercase().contains(w));
    names.iter().filter(found).cloned().collect()
}

/// The favorites first, then the other names. Each group keeps the order of `found`.
fn favorites_first(found: Vec<String>, favorites: &[String]) -> Vec<String> {
    let (mut yes, no): (Vec<String>, Vec<String>) = found.into_iter().partition(|n| favorites.contains(n));
    yes.extend(no);
    yes
}

impl AgentPicker {
    pub(super) fn new(menu: AgentMenu, window: &mut Window, cx: &mut Context<KartaroApp>) -> Entity<Self> {
        let app = cx.weak_entity();
        let owner = cx.entity();
        cx.new(|cx| {
            // The efforts of a model come in the background.
            cx.observe(&owner, |this: &mut Self, _, cx| {
                if this.drop_invalid_effort(cx) {
                    cx.emit(AgentPicked(this.choice.clone()));
                    cx.notify();
                }
            })
            .detach();
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search or write a name"));
            cx.subscribe_in(&search, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.pick_text(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            })
            .detach();
            Self {
                app,
                menu,
                choice: AgentChoice::default(),
                team: false,
                mode: None,
                project: None,
                folder: PathBuf::new(),
                open: None,
                check_effort: false,
                search,
            }
        })
    }

    /// A picker that also offers the members of the project.
    pub(super) fn with_team(menu: AgentMenu, window: &mut Window, cx: &mut Context<KartaroApp>) -> Entity<Self> {
        let picker = Self::new(menu, window, cx);
        picker.update(cx, |p, _| p.team = true);
        picker
    }

    /// Shows the saved values. The caller can call it at each render.
    pub(super) fn sync(
        &mut self,
        choice: &AgentChoice,
        mode: Option<RunMode>,
        project: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if self.choice == *choice && self.mode == mode && self.project.as_deref() == project {
            return;
        }
        self.choice = choice.clone();
        self.mode = mode;
        self.project = project.map(String::from);
        self.open = None;
        self.check_effort = false;
        cx.notify();
    }

    fn pick_agent(&mut self, agent: String, cx: &mut Context<Self>) {
        if self.choice.agent != agent || self.choice.member.is_some() {
            // The options are for one CLI only.
            self.choose(AgentChoice::of(agent), cx);
        }
    }

    /// A member brings its preset, so the choice has no other value (P-132).
    fn pick_member(&mut self, member: i64, cx: &mut Context<Self>) {
        if self.choice.member != Some(member) {
            self.choose(AgentChoice { member: Some(member), ..Default::default() }, cx);
        }
    }

    fn choose(&mut self, choice: AgentChoice, cx: &mut Context<Self>) {
        self.choice = choice;
        self.check_effort = false;
        cx.emit(AgentPicked(self.choice.clone()));
        cx.notify();
    }

    fn pick(&mut self, option: AgentOption, text: String, cx: &mut Context<Self>) {
        match option {
            AgentOption::Profile => self.choice.profile = text,
            AgentOption::Model => self.choice.model = text,
            AgentOption::Effort => self.choice.effort = text,
        }
        self.open = None;
        self.check_effort = option == AgentOption::Model && !self.choice.effort.is_empty();
        if self.check_effort {
            self.load(AgentOption::Effort, false, cx);
            self.drop_invalid_effort(cx);
        }
        cx.emit(AgentPicked(self.choice.clone()));
        cx.notify();
    }

    /// After a change of the model, empties an effort that the new model does not take (P-148).
    fn drop_invalid_effort(&mut self, cx: &gpui::App) -> bool {
        if !self.check_effort {
            return false;
        }
        let Some((names, exact)) = self.names(AgentOption::Effort, cx).ok() else { return false };
        self.check_effort = false;
        let invalid = exact && !names.contains(&self.choice.effort);
        if invalid {
            self.choice.effort.clear();
        }
        invalid
    }

    /// `Enter` in the search: the name with the same text, else the first match, else the text.
    fn pick_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(option) = self.open else { return };
        let text = self.search.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let (names, exact) = match self.names(option, cx) {
            Ok(list) => list,
            // The efforts of the model are not known yet.
            Err(_) if option == AgentOption::Effort => return,
            Err(_) => Default::default(),
        };
        let found = if names.contains(&text) { None } else { matches(&names, &text).into_iter().next() };
        if exact && found.is_none() && !names.contains(&text) {
            return;
        }
        self.pick(option, found.unwrap_or(text), cx);
    }

    /// The choice with the defaults of Settings.
    fn resolved(&self, config: &Config) -> AgentChoice {
        match self.menu {
            AgentMenu::Fixed => self.choice.clone(),
            _ => config.resolve(self.choice.clone(), self.mode.unwrap_or(RunMode::Headless)),
        }
    }

    fn list_key(&self, option: AgentOption, config: &Config) -> AgentListKey {
        let folder = if option == AgentOption::Profile { self.folder.clone() } else { PathBuf::new() };
        let model = if option == AgentOption::Effort { self.resolved(config).model } else { String::new() };
        (name(option), self.choice.agent.clone(), folder, model)
    }

    /// The names of the list, and `true` when the option takes no other name. `Err` has the text for a
    /// list that is not ready.
    fn names(&self, option: AgentOption, cx: &gpui::App) -> Result<(Vec<String>, bool), String> {
        let Some(app) = self.app.upgrade() else { return Ok(Default::default()) };
        let app = app.read(cx);
        match app.agent_lists.get(&self.list_key(option, &app.config)) {
            Some(AgentList::Ready { names, exact }) => Ok((names.clone(), *exact)),
            Some(AgentList::Failed(e)) => Err(e.clone()),
            Some(AgentList::Loading) | None => Err("Reading the list…".into()),
        }
    }

    fn set_open(&mut self, option: AgentOption, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !open {
            if self.open == Some(option) {
                self.open = None;
            }
            return cx.notify();
        }
        self.open = Some(option);
        if option == AgentOption::Profile
            && let Some(app) = self.app.upgrade()
        {
            self.folder = app.read(cx).profile_folder(self.project.as_deref()).unwrap_or_default();
        }
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.load(option, false, cx);
        // The popover takes the focus when it opens.
        cx.defer_in(window, |this, window, cx| this.search.update(cx, |s, cx| s.focus(window, cx)));
        cx.notify();
    }

    fn favorites(&self, cx: &gpui::App) -> Vec<String> {
        let Some(app) = self.app.upgrade() else { return Vec::new() };
        app.read(cx).config.favorite_models(&self.choice.agent).to_vec()
    }

    /// Marks or unmarks a favorite model. The list stays open and the search keeps the focus.
    fn toggle_favorite(&self, name: &str, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.app.update(cx, |app, cx| app.set_favorite_model(&self.choice.agent, name, on, cx));
        cx.notify();
        cx.defer_in(window, |this, window, cx| this.search.update(cx, |s, cx| s.focus(window, cx)));
    }

    fn load(&mut self, option: AgentOption, again: bool, cx: &mut Context<Self>) {
        let _ = self.app.update(cx, |app, cx| {
            let key = self.list_key(option, &app.config);
            app.load_agent_list(key, again, cx);
        });
    }

    /// The button of one option, with its list.
    fn option_button(&self, option: AgentOption, default: &str, cx: &mut Context<Self>) -> AnyElement {
        let current = value(&self.choice, option);
        let what = name(option);
        let label = match (current.is_empty(), default.is_empty()) {
            (false, _) => format!("{}{}: {current}", what[..1].to_uppercase(), &what[1..]),
            (true, false) => format!("Default {what}: {default}"),
            (true, true) if option == AgentOption::Profile => "No profile".into(),
            (true, true) => format!("Default {what}"),
        };
        let icon = match option {
            AgentOption::Profile => Lucide::CircleUser,
            AgentOption::Model => Lucide::Bot,
            AgentOption::Effort => Lucide::Gauge,
        };
        let muted = cx.theme().muted_foreground;
        let trigger = Button::new(what).outline().small().child(
            h_flex()
                .gap_1p5()
                .min_w_0()
                .when(current.is_empty(), |d| d.text_color(muted))
                .child(Icon::new(icon).xsmall())
                .child(div().max_w(px(230.)).truncate().child(label))
                .child(Icon::new(IconName::ChevronDown).xsmall()),
        );
        let (weak, list) = (cx.weak_entity(), cx.weak_entity());
        Popover::new(("agent-option", option as usize))
            .p_1()
            .open(self.open == Some(option))
            .on_open_change(move |open, window, cx| {
                let _ = weak.update(cx, |this, cx| this.set_open(option, *open, window, cx));
            })
            .trigger(trigger)
            .content(move |_, _, cx| {
                list.update(cx, |this, cx| this.render_list(option, cx)).unwrap_or_else(|_| div().into_any_element())
            })
            .into_any_element()
    }

    fn render_list(&self, option: AgentOption, cx: &mut Context<Self>) -> AnyElement {
        let text = self.search.read(cx).value().trim().to_string();
        let current = value(&self.choice, option).clone();
        let muted = cx.theme().muted_foreground;
        let favorites = self.favorites(cx);
        let note = |text: String| div().px_2().py_1().text_xs().text_color(muted).child(text).into_any_element();
        let row = |i: usize, label: String, picked: String, on: bool, cx: &mut Context<Self>| {
            Button::new(("agent-value", i))
                .ghost()
                .small()
                .w_full()
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .when(on, |d| d.child(Icon::new(IconName::Check).xsmall())),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick(option, picked.clone(), cx)))
                .into_any_element()
        };
        let mut items = Vec::new();
        if text.is_empty() {
            let label = if option == AgentOption::Profile { "No profile" } else { "Default" };
            items.push(row(0, label.into(), String::new(), current.is_empty(), cx));
        }
        let names = self.names(option, cx);
        let closed = match &names {
            Ok((names, exact)) => *exact || names.contains(&text),
            Err(_) => option == AgentOption::Effort,
        };
        if !text.is_empty() && !closed {
            items.push(row(1, format!("Use “{text}”"), text.clone(), false, cx));
        }
        match names {
            Ok((names, exact)) => {
                let found = matches(&names, &text);
                let found = if option == AgentOption::Model { favorites_first(found, &favorites) } else { found };
                for (i, n) in found.iter().take(SHOWN).enumerate() {
                    if option != AgentOption::Model {
                        items.push(row(i + 2, n.clone(), n.clone(), *n == current, cx));
                        continue;
                    }
                    let favorite = favorites.contains(n);
                    let icon = if favorite { IconName::StarFill } else { IconName::Star };
                    let tip = if favorite { "Remove from favorites" } else { "Add to favorites" };
                    let (name, picked) = (n.clone(), n.clone());
                    let star =
                        Button::new(("agent-favorite", i)).icon(Icon::new(icon)).ghost().small().tooltip(tip).on_click(
                            cx.listener(move |this, _, window, cx| this.toggle_favorite(&name, !favorite, window, cx)),
                        );
                    items.push(
                        h_flex()
                            .w_full()
                            .gap_1()
                            .child(
                                Button::new(("agent-value", i + 2))
                                    .ghost()
                                    .small()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .gap_2()
                                            .child(div().flex_1().min_w_0().truncate().child(picked.clone()))
                                            .when(picked == current, |d| d.child(Icon::new(IconName::Check).xsmall())),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| this.pick(option, picked.clone(), cx))),
                            )
                            .child(star)
                            .into_any_element(),
                    );
                }
                if found.len() > SHOWN {
                    items.push(note(format!("{} more. Write a part of the name.", found.len() - SHOWN)));
                }
                if names.is_empty() {
                    let text = if exact {
                        "No effort to select for this model."
                    } else {
                        "No list. Write the name that the CLI knows."
                    };
                    items.push(note(text.into()));
                } else if option == AgentOption::Effort && !exact {
                    items.push(note("The CLI does not tell which efforts this model takes.".into()));
                }
            }
            Err(e) => items.push(note(e)),
        }
        let again = Button::new("agent-list-again")
            .icon(Icon::new(Lucide::RefreshCw))
            .ghost()
            .small()
            .tooltip("Read the list again")
            .on_click(cx.listener(move |this, _, _, cx| this.load(option, true, cx)));
        v_flex()
            .w(px(320.))
            .gap_1()
            .child(
                h_flex().gap_1().child(div().flex_1().min_w_0().child(Input::new(&self.search).small())).child(again),
            )
            .child(v_flex().id("agent-values").max_h(px(280.)).overflow_y_scroll().children(items))
            .into_any_element()
    }

    fn agent_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let app = self.app.upgrade()?;
        let app = app.read(cx);
        let current = self.choice.agent.clone();
        let mut options = app.agent_options(&current);
        let empty = match self.menu {
            AgentMenu::Fixed => return None,
            AgentMenu::Agents => None,
            AgentMenu::OrEmpty(name) => Some(name.to_string()),
        };
        let member = self.choice.member;
        let members: Vec<(String, i64)> = match self.project.as_deref().filter(|_| self.team) {
            Some(project) => {
                let team = app.team_of(project).into_iter();
                team.map(|m| (app.agent_name("", Some(m.id)), m.id)).collect()
            }
            None => Vec::new(),
        };
        let label = match (&empty, member.and_then(|id| app.member_of(id))) {
            (_, Some(member)) => member.name.clone(),
            (Some(name), None) if current.is_empty() => name.clone(),
            _ => app.agent_label(&current),
        };
        // The empty choice stays first, then the members, then the CLIs.
        if let Some(name) = &empty {
            options.insert(0, (name.clone(), String::new()));
        }
        let first = usize::from(empty.is_some());
        let weak = cx.weak_entity();
        let button = Button::new("agent")
            .child(
                h_flex()
                    .gap_1p5()
                    .child(
                        Icon::new(if member.is_some() { Lucide::CircleUser } else { Lucide::SquareTerminal }).xsmall(),
                    )
                    .child(label)
                    .child(Icon::new(IconName::ChevronDown).xsmall()),
            )
            .outline()
            .small()
            .dropdown_menu(move |mut menu, _, _| {
                for (i, (label, value)) in options.clone().into_iter().enumerate() {
                    if i == first && !members.is_empty() {
                        for (label, id) in members.clone() {
                            let weak = weak.clone();
                            let item = PopupMenuItem::new(label).checked(member == Some(id));
                            menu = menu.item(item.on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |this, cx| this.pick_member(id, cx));
                            }));
                        }
                        menu = menu.separator();
                    }
                    let weak = weak.clone();
                    let item = PopupMenuItem::new(label).checked(member.is_none() && value == current);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| this.pick_agent(value.clone(), cx));
                    }));
                }
                menu
            });
        Some(button.into_any_element())
    }
}

impl Render for AgentPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = h_flex().w_full().gap_1p5().flex_wrap();
        let Some(app) = self.app.upgrade() else { return row };
        let app = app.read(cx);
        // A member has a closed preset: a short text shows it, with no fields (P-138).
        if self.choice.member.is_some() {
            let preset = app.member_preset(&self.choice);
            let mut text = app.agent_label(&preset.agent);
            if !preset.options().is_empty() {
                text += &format!(" · {}", preset.options());
            }
            let muted = cx.theme().muted_foreground;
            let text = div().min_w_0().truncate().text_xs().text_color(muted).child(text);
            return row.items_center().children(self.agent_button(cx)).child(text);
        }
        let agent = self.choice.agent.clone();
        let config = &app.config;
        let default = self.resolved(config);
        // An empty agent has no options: its defaults are in Settings.
        let shown: Vec<AgentOption> = [AgentOption::Profile, AgentOption::Model, AgentOption::Effort]
            .into_iter()
            .filter(|o| !agent.is_empty() && config.takes(&agent, *o, self.mode))
            .collect();
        let only_headless = !agent.is_empty()
            && !shown.contains(&AgentOption::Effort)
            && config.takes(&agent, AgentOption::Effort, None);
        row.children(self.agent_button(cx))
            .children(shown.into_iter().map(|o| self.option_button(o, value(&default, o), cx)).collect::<Vec<_>>())
            .when(only_headless, |d| {
                let muted = cx.theme().muted_foreground;
                d.child(div().text_xs().text_color(muted).child("The effort works only headless."))
            })
    }
}

impl KartaroApp {
    /// The folder where a CLI looks for the profiles of a project.
    fn profile_folder(&self, project: Option<&str>) -> Option<PathBuf> {
        let repo = project.and_then(|key| self.svc.repo_path(key).or_log("read.repo_path").flatten());
        repo.or_else(|| std::env::var_os("HOME").map(PathBuf::from))
    }

    /// Asks the CLI for its names in the background. A list that is known stays, unless `again`.
    pub(super) fn load_agent_list(&mut self, key: AgentListKey, again: bool, cx: &mut Context<Self>) {
        match self.agent_lists.get(&key) {
            Some(AgentList::Loading) => return,
            Some(AgentList::Ready { .. }) if !again => return,
            _ => {}
        }
        self.agent_lists.insert(key.clone(), AgentList::Loading);
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let (what, bin, folder, model) = key.clone();
            let job = async move {
                if what == name(AgentOption::Effort) {
                    let list = models::efforts(&bin, &model);
                    return Ok((list.names, list.exact));
                }
                let names = if what == name(AgentOption::Profile) {
                    models::profiles(&bin, &folder)
                } else {
                    models::models(&config, &bin)
                };
                names.map(|names| (names, false))
            };
            let result = cx.background_spawn(job).await;
            let _ = this.update(cx, |this, cx| {
                let list = match result {
                    Ok((names, exact)) => AgentList::Ready { names, exact },
                    Err(e) => AgentList::Failed(e.to_string()),
                };
                this.agent_lists.insert(key, list);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_needs_all_the_words() {
        let names = ["openai/gpt-6", "anthropic/claude-opus", "opencode/opus-free"].map(String::from);
        assert_eq!(matches(&names, "OPUS claude"), ["anthropic/claude-opus"]);
        assert_eq!(matches(&names, "").len(), 3);
        assert!(matches(&names, "x").is_empty());
    }

    #[test]
    fn favorites_come_first() {
        let found = ["a", "b", "c", "d"].map(String::from).to_vec();
        let favorites = ["d".to_string(), "b".to_string(), "x".to_string()];
        assert_eq!(favorites_first(found, &favorites), ["b", "d", "a", "c"]);
    }
}
