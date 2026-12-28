use crate::{
    chat::Pending,
    errors,
    i18n::{Translate, find as t},
    overlay,
    pages::tag_name,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};
use turbocord_core::{
    Key, Location, Snowflake,
    client::{ForumPost, NewMessage},
};
use turbocord_model::{ChannelFlags, ForumTag, Permissions};
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, chip, text_area, text_field},
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

/// What servers accept.
const MAX_TITLE: usize = 100;
const MAX_TAGS: usize = 5;

/// Writes a post in a forum.
pub fn open(forum: Key, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Post::new(forum, window, cx));
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).title, window);
}

struct Post {
    forum: Key,
    title: Entity<InputState>,
    text: Entity<TextareaState>,
    known: Vec<ForumTag>,
    needs_tag: bool,
    tags: Vec<Snowflake>,
    files: Vec<Pending>,
    problem: Option<SharedString>,
    busy: bool,
    _typed: [Subscription; 2],
}

impl Post {
    fn new(forum: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx));
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(5, 12));
        let typed = [
            cx.subscribe(&title, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&text, |_, _, _: &InputEvent, cx| cx.notify()),
        ];
        let (known, needs_tag) = cx.core().read(|s| {
            let Some(channel) = s.channel(forum) else { return Default::default() };
            let manages = s.permissions(forum).contains(Permissions::MANAGE_THREADS);
            let usable = channel.available_tags.iter().filter(|t| manages || !t.moderated);
            (usable.cloned().collect::<Vec<_>>(), channel.flags.contains(ChannelFlags::REQUIRE_TAG))
        });
        Self {
            forum,
            title,
            text,
            needs_tag: needs_tag && !known.is_empty(),
            known,
            tags: Vec::new(),
            files: Vec::new(),
            problem: None,
            busy: false,
            _typed: typed,
        }
    }

    fn is_ready(&self, cx: &App) -> bool {
        let title = self.title.read(cx).value();
        let filled = !self.text.read(cx).value().trim().is_empty() || !self.files.is_empty();
        let fits = !title.trim().is_empty() && title.chars().count() <= MAX_TITLE;
        !self.busy && fits && filled && (!self.needs_tag || !self.tags.is_empty())
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let _ = this.update(cx, |this, cx| {
                    this.files.extend(paths.iter().filter_map(|p| Pending::file(p)));
                    this.files.truncate(10);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        (self.busy, self.problem) = (true, None);
        cx.notify();
        let post = ForumPost {
            name: self.title.read(cx).value().trim().to_owned(),
            applied_tags: self.tags.clone(),
            message: NewMessage::text(self.text.read(cx).value().trim()),
            ..Default::default()
        };
        // Kept here too, in case it has to be tried again.
        let files = self.files.iter().map(|f| f.upload.clone()).collect();
        let (core, forum) = (cx.core().clone(), self.forum);
        cx.spawn_in(window, async move |this, cx| {
            let made = core.create_post(forum, post, files, None).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match made {
                    Ok(thread) => {
                        let core = cx.core().clone();
                        window.defer(cx, move |window, cx| {
                            overlay::close(window, cx);
                            cx.spawn(async move |_| {
                                let thread = forum.with(thread.id);
                                if core.go_to_channel(thread).await.is_err() {
                                    core.go(Location::Channel(forum));
                                }
                            })
                            .detach();
                        });
                    }
                    Err(e) => this.problem = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Post {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let ready = self.is_ready(cx);
        let full = self.tags.len() >= MAX_TAGS;
        let tags = self.known.iter().map(|tag| {
            let (id, on) = (tag.id, self.tags.contains(&tag.id));
            chip(
                ("tag", id.0),
                tag_name(tag),
                on,
                cx.listener(move |this, on: &bool, _, cx| {
                    this.tags.retain(|t| *t != id);
                    this.tags.extend((*on && this.tags.len() < MAX_TAGS).then_some(id));
                    cx.notify();
                }),
            )
            .disabled(full && !on)
        });
        let tags: Vec<_> = tags.collect();
        let small = |text: SharedString, ink| div().type_scale(Type::Small).text_color(color(ink)).child(text);
        let muted = ColorRole::ON_SURFACE_VARIANT;
        let files = self.files.iter().enumerate().map(|(i, file)| {
            div()
                .id(("file", i))
                .flex()
                .items_center()
                .gap(px(6.0))
                .type_scale(Type::Small)
                .cursor_pointer()
                .child(icon(Glyph::Attach, px(14.0)))
                .child(div().min_w_0().truncate().child(file.name().to_owned()))
                .child(icon(Glyph::Close, px(14.0)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.files.remove(i);
                    cx.notify();
                }))
        });
        let files: Vec<_> = files.collect();
        let needs = (self.needs_tag && self.tags.is_empty()).then(|| small(cx.t(t::TAG_NEEDED), muted));
        dialog("post", cx.t(t::NEW_POST), |window, cx| _ = overlay::close(window, cx))
            .width(560.0)
            // A press next to it must not lose what was written.
            .dismiss_on_scrim(false)
            .content(
                dialog_body()
                    .child(text_field("title", &self.title, cx.t(t::POST_TITLE), cx).max_length(MAX_TITLE))
                    .child(text_area("text", &self.text, cx.t(t::POST_TEXT), cx))
                    .when(!tags.is_empty(), |d| {
                        d.child(small(cx.t(t::TAGS), muted))
                            .child(div().flex().flex_wrap().gap(px(m.gap)).children(tags))
                            .children(needs)
                    })
                    .children(files)
                    .child(
                        div().flex().child(
                            button("files", cx.t(t::ADD_FILES), Emphasis::Tonal, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                        ),
                    )
                    .children(self.problem.clone().map(|e| small(e, ColorRole::ERROR))),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("publish", cx.t(t::POST_ACTION), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.publish(window, cx))),
            )
    }
}
