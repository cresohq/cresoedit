//! `/` and `@` in a message from the phone: the commands and skills it offers, and the attachments
//! made of what the user picked.

use std::path::Path;

use creso_agents::{ContextAttachment, place_mentions};
use creso_core::prompt_skills::PromptSkills;
use creso_remote::{
    MentionError, PromptCommandDto, PromptCommandsDto, PromptCommandsReply, PromptMentions,
    PromptSkillDto,
};

use super::AgentRegistry;
use crate::context::{Cx, ReadCx};
use crate::words::ChatText;

impl AgentRegistry {
    /// Tells the phone what `/` offers in the chat `chat_id`. Without an answer it hears that the
    /// chat is not open.
    pub(super) fn reply_prompt_commands(
        cwd: &Path,
        chat_id: &str,
        reply: PromptCommandsReply,
        cx: &Cx<'_>,
    ) {
        let Some(runtime) = cx.global::<Self>().workspaces.get(cwd) else {
            return;
        };
        let Some(session) = runtime.session_by_chat_id(chat_id) else {
            return;
        };
        let commands = runtime.session_commands(session).iter();
        let commands = commands.map(|command| PromptCommandDto {
            name: command.name.clone(),
            description: command.description.clone(),
            input_hint: command.input_hint.clone(),
        });
        let skills = cx.settings().map(|settings| &settings.skills);
        let skills = skills.into_iter().flat_map(PromptSkills::iter);
        let skills = skills.map(|(name, text)| PromptSkillDto {
            name: name.to_owned(),
            description: first_line(text).to_owned(),
        });
        reply.respond(PromptCommandsDto {
            commands: commands.collect(),
            skills: skills.collect(),
        });
    }

    /// The text of a message and its attachments, as if both came from the computer. The server
    /// has looked up the files; `cwd` is the folder they are in.
    pub(super) fn attach_mentions(
        cwd: &Path,
        text: &str,
        mentions: &PromptMentions,
        cx: &ReadCx<'_>,
    ) -> Result<(String, Vec<ContextAttachment>), MentionError> {
        let settings = cx.settings();
        if !mentions.files.is_empty() && settings.is_some_and(|settings| !settings.file_mentions) {
            return Err(MentionError::FilesOff);
        }
        let files = mentions.files.iter().map(|file| {
            let path = file.path_in(cwd);
            let path = path.ok_or_else(|| MentionError::File(file.path.clone()))?;
            Ok((file.text.clone(), ContextAttachment::for_path(&path)))
        });
        let skills = mentions.skills.iter().map(|skill| {
            let text = settings.and_then(|settings| settings.skills.get(&skill.name));
            let text = text.ok_or_else(|| MentionError::Skill(skill.name.clone()))?;
            let label = ChatText::Skill {
                name: skill.name.clone(),
                lines: text.lines().count(),
            };
            let chip = ContextAttachment::for_skill(label.text(), text.to_owned());
            Ok((skill.text.clone(), chip))
        });
        let picked = files.chain(skills).collect::<Result<Vec<_>, _>>()?;
        Ok(place_mentions(text, picked))
    }
}

/// What a skill does, as the menu on the computer shows it.
fn first_line(text: &str) -> &str {
    let mut lines = text.lines().map(str::trim);
    lines.find(|line| !line.is_empty()).unwrap_or_default()
}

#[cfg(test)]
mod tests;
