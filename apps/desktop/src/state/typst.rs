//! The Typst editor and the render belonging to its current source.

use std::sync::{Arc, Weak};

use matrix_core::{AccountId, Command, Outgoing, RequestId, TimelineKey, Upload};
use rune::{TextEdit, Tx};

use super::{ComposerTarget, Modal, Notice, Purpose, State, composer::ReplyTarget, drafts, timeline_view};
use crate::i18n::tf;
use crate::platform::typst::{RenderError, Rendering};

#[derive(Debug, Default)]
pub struct TypstForm {
    pub source: TextEdit,
    owner: Option<drafts::Owner>,
    preview: Option<(String, TypstPreview)>,
    submission: Submission,
}

#[derive(Debug, Default)]
enum Submission {
    #[default]
    Draft,
    Sending {
        request: RequestId,
        reply_to: Option<ReplyTarget>,
    },
    Failed {
        reply_to: Option<ReplyTarget>,
    },
}

#[derive(Debug)]
pub enum TypstPreview {
    Rendering(Arc<()>),
    Ready(Rendering),
    Failed(RenderError),
}

impl TypstForm {
    pub fn sending(&self) -> bool {
        matches!(self.submission, Submission::Sending { .. })
    }

    pub fn failed(&self) -> bool {
        matches!(self.submission, Submission::Failed { .. })
    }

    pub fn preview(&self) -> Option<&TypstPreview> {
        self.preview.as_ref().filter(|(source, _)| source == &self.source.text).map(|(_, preview)| preview)
    }

    pub fn can_render(&self) -> bool {
        !self.sending()
            && !self.source.text.trim().is_empty()
            && !matches!(self.preview(), Some(TypstPreview::Rendering(_) | TypstPreview::Ready(_)))
    }
}

impl State {
    pub fn show_typst_source(&mut self, key: &TimelineKey, event_id: &str) {
        let Some(source) = self
            .active_account()
            .and_then(|account| account.timeline(key))
            .and_then(|timeline| timeline.messages().find(|message| message.event_id == event_id))
            .and_then(|message| message.typst_source.clone())
        else {
            return;
        };
        self.popover = None;
        self.modal = Some(Modal::TypstSource(source));
    }

    pub fn open_typst(&mut self, target: ComposerTarget) {
        let (Some(account), Some(key)) = (self.nav.account.clone(), self.composer_key(target)) else { return };
        if self.composer(target).editing.is_some() {
            return;
        }
        let owner = (account, key);
        if self.typst_form.owner.as_ref() != Some(&owner) {
            self.keep_typst_draft();
            self.typst_form = self.typst_drafts.remove(&owner).unwrap_or_else(|| TypstForm {
                owner: Some(owner),
                source: super::focused(TextEdit::new("")),
                ..TypstForm::default()
            });
        }
        self.popover = None;
        self.modal = Some(Modal::Typst);
        self.dialog_here();
        self.render_next_typst();
    }

    pub fn discard_failed_typst(&mut self) {
        if !matches!(self.modal, Some(Modal::Typst)) || !self.typst_form.failed() {
            return;
        }
        let destination = self.typst_destination().map(|(target, _, _)| target);
        let form = std::mem::take(&mut self.typst_form);
        if let Submission::Failed { reply_to } = form.submission
            && let Some(target) = destination
            && self.composer(target).reply_to.is_none()
        {
            self.composer_mut(target).reply_to = reply_to;
        }
        self.close_modal();
    }

    pub(super) fn forget_typst(&mut self, account: &AccountId) {
        self.typst_drafts.retain(|(owner, _), _| owner != account);
        self.pending.retain(|_, purpose| !matches!(purpose, Purpose::SendTypst((owner, _)) if owner == account));
        if self.typst_form.owner.as_ref().is_some_and(|(owner, _)| owner == account) {
            self.typst_form = TypstForm::default();
            if matches!(self.modal, Some(Modal::Typst)) {
                self.close_modal();
            }
        }
    }

    pub(super) fn keep_typst_draft(&mut self) {
        let mut form = std::mem::take(&mut self.typst_form);
        if !matches!(form.submission, Submission::Draft)
            && let Some(owner) = form.owner.clone()
        {
            if matches!(form.preview, Some((_, TypstPreview::Rendering(_)))) {
                form.preview = None;
            }
            self.typst_drafts.insert(owner, form);
        }
    }

    pub fn typst_source_changed(&mut self) {
        if self.typst_form.preview().is_none() {
            // Dropping a stale preview also tells the worker to skip its remaining work.
            self.typst_form.preview = None;
        }
    }

    pub fn preview_typst(&mut self) {
        if !matches!(self.modal, Some(Modal::Typst)) || !self.typst_form.can_render() {
            return;
        }
        self.typst_form.preview = Some((self.typst_form.source.text.clone(), TypstPreview::Rendering(Arc::new(()))));
        self.render_next_typst();
    }

    fn render_next_typst(&mut self) {
        if self.typst_rendering || !matches!(self.modal, Some(Modal::Typst)) {
            return;
        }
        let Some((source, TypstPreview::Rendering(request))) = &self.typst_form.preview else { return };
        // The current editor owns the only queued preview. Closing it drops the request.
        let (source, request) = (source.clone(), Arc::downgrade(request));
        self.typst_rendering = true;
        if let Some(result) = self.shell.render_typst(source, request.clone()) {
            self.typst_rendered(&request, result);
        }
    }

    pub fn typst_rendered(&mut self, request: &Weak<()>, result: Result<Rendering, RenderError>) {
        self.typst_rendering = false;
        if let Some((_, preview)) = &mut self.typst_form.preview
            && matches!(preview, TypstPreview::Rendering(active) if Weak::ptr_eq(&Arc::downgrade(active), request))
        {
            *preview = match result {
                Ok(rendering) => TypstPreview::Ready(rendering),
                Err(error) => TypstPreview::Failed(error),
            };
        }
        self.render_next_typst();
    }

    fn typst_destination(&self) -> Option<(ComposerTarget, &AccountId, &TimelineKey)> {
        let (account, key) = self.typst_form.owner.as_ref()?;
        let target = if key.thread.is_some() { ComposerTarget::Thread } else { ComposerTarget::Room };
        (self.nav.account.as_ref() == Some(account) && self.composer_key(target).as_ref() == Some(key))
            .then_some((target, account, key))
    }

    pub fn can_send_typst(&self) -> bool {
        !self.typst_form.sending()
            && self.typst_destination().is_some()
            && matches!(self.typst_form.preview(), Some(TypstPreview::Ready(_)))
    }

    pub fn send_typst(&mut self, tx: &mut Tx) {
        if self.typst_form.sending() || !matches!(self.modal, Some(Modal::Typst)) {
            return;
        }
        let Some((target, account, key)) = self.typst_destination() else { return };
        let Some(TypstPreview::Ready(rendered)) = self.typst_form.preview() else { return };
        let (account, key) = (account.clone(), key.clone());
        let message = Outgoing::Typst {
            upload: Upload::Bytes { name: "typst.png".into(), bytes: rendered.png.clone() },
            source: self.typst_form.source.text.clone(),
        };
        let reply_to = match std::mem::take(&mut self.typst_form.submission) {
            Submission::Failed { reply_to } => reply_to,
            _ => self.composer_mut(target).reply_to.take(),
        };
        let command = Command::Send {
            account: account.clone(),
            key: key.clone(),
            reply_to: reply_to.as_ref().map(|reply| reply.event_id.clone()),
            message,
        };
        let request = self.dispatch(command, Purpose::SendTypst((account, key)));
        self.typst_form.submission = Submission::Sending { request, reply_to };
        tx.scroll_to_bottom(timeline_view(target));
    }

    pub(super) fn typst_send_finished(&mut self, owner: &drafts::Owner, request: RequestId, error: Option<String>) {
        let active = self.typst_form.owner.as_ref() == Some(owner);
        let form = if active { Some(&mut self.typst_form) } else { self.typst_drafts.get_mut(owner) };
        let Some(form) = form else { return };
        let Submission::Sending { request: pending, reply_to } = &mut form.submission else { return };
        if *pending != request {
            return;
        }
        if let Some(error) = error {
            form.submission = Submission::Failed { reply_to: reply_to.take() };
            self.notice = Some(Notice::problem(tf!("notice.not_sent", error = error)));
            return;
        }
        if active {
            self.typst_form = TypstForm::default();
            if matches!(self.modal, Some(Modal::Typst)) {
                self.close_modal();
            }
        } else {
            self.typst_drafts.remove(owner);
        }
    }
}
