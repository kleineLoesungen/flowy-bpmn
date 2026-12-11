//! E-mail digests over SMTP, only if `SMTP_URL` is set (ADR 13).

use std::fmt::Write as _;

use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart, header::ContentType};
use lettre::{AsyncSmtpTransport, AsyncTransport as _, Message, Tokio1Executor};

use crate::db::MessageRow;

pub struct Mailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    /// `https://<domain>`, to turn message paths into links.
    public_url: String,
}

impl Mailer {
    /// `None` without `SMTP_URL`; an error if it is set but unusable.
    pub fn from_env() -> Result<Option<Self>, String> {
        let Ok(url) = std::env::var("SMTP_URL") else {
            return Ok(None);
        };
        if url.trim().is_empty() {
            return Ok(None);
        }
        let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(url.trim())
            .map_err(|error| format!("SMTP_URL is not usable: {error}"))?
            .build();
        let from = std::env::var("MAIL_FROM")
            .map_err(|_| "MAIL_FROM must be set together with SMTP_URL".to_owned())?
            .parse()
            .map_err(|error| format!("MAIL_FROM is not an address: {error}"))?;
        Ok(Some(Self {
            transport,
            from,
            public_url: public_url(),
        }))
    }

    /// A mailer that is never asked to send.
    #[cfg(test)]
    pub fn for_tests() -> Self {
        Self {
            transport: AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous("localhost").build(),
            from: "flowy <flowy@example.com>".parse().expect("valid address"),
            public_url: String::new(),
        }
    }

    /// A mail another service asks for (e.g. a workflow step): plain text,
    /// optionally with text attachments.
    pub async fn send_mail(&self, mail: &OutgoingMail) -> Result<(), String> {
        let mut builder = Message::builder()
            .from(self.from.clone())
            .subject(&mail.subject);
        for to in &mail.to {
            builder = builder.to(to
                .parse::<Mailbox>()
                .map_err(|error| format!("{to}: {error}"))?);
        }
        let message = if mail.attachments.is_empty() {
            builder
                .header(ContentType::TEXT_PLAIN)
                .body(mail.text.clone())
        } else {
            let mut parts = MultiPart::mixed().singlepart(SinglePart::plain(mail.text.clone()));
            for attachment in &mail.attachments {
                let content_type = ContentType::parse(&attachment.content_type)
                    .map_err(|error| format!("{}: {error}", attachment.name))?;
                parts = parts.singlepart(
                    Attachment::new(attachment.name.clone())
                        .body(attachment.content.clone(), content_type),
                );
            }
            builder.multipart(parts)
        }
        .map_err(|error| error.to_string())?;
        self.transport
            .send(message)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    /// One mail with all pending messages of a user.
    pub async fn send_digest(
        &self,
        to: &str,
        name: Option<&str>,
        messages: &[MessageRow],
    ) -> Result<(), String> {
        let to = Mailbox::new(
            name.map(str::to_owned),
            to.parse().map_err(|error| format!("{error}"))?,
        );
        let mail = Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject(subject(messages))
            .header(ContentType::TEXT_PLAIN)
            .body(digest_text(messages, &self.public_url))
            .map_err(|error| error.to_string())?;
        self.transport
            .send(mail)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

/// A mail to send now, already checked.
#[derive(Debug, Clone)]
pub struct OutgoingMail {
    pub to: Vec<String>,
    pub subject: String,
    pub text: String,
    pub attachments: Vec<OutgoingAttachment>,
}

#[derive(Debug, Clone)]
pub struct OutgoingAttachment {
    pub name: String,
    pub content_type: String,
    pub content: String,
}

/// `PUBLIC_URL`, without a trailing slash.
pub fn public_url() -> String {
    std::env::var("PUBLIC_URL")
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_owned()
}

fn subject(messages: &[MessageRow]) -> String {
    match messages {
        [only] => only.title.clone(),
        _ => format!("{} Neuigkeiten in flowy", messages.len()),
    }
}

fn digest_text(messages: &[MessageRow], public_url: &str) -> String {
    let mut text = String::new();
    for message in messages {
        let _ = write!(
            text,
            "• {}
  {}
  {public_url}/{}

",
            message.title,
            message.body,
            message.url.trim_start_matches('/')
        );
    }
    text.push_str(
        "Du bekommst diese Mail, weil du in flowy unter Mehr → Benachrichtigungen \
         Mails gewählt hast. Dort kannst du sie auch abschalten.\n",
    );
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn message(title: &str) -> MessageRow {
        MessageRow {
            id: Uuid::nil(),
            user_id: "bob".to_owned(),
            title: title.to_owned(),
            body: "Urlaubsantrag · gestartet von Ada".to_owned(),
            url: "/#tasks".to_owned(),
        }
    }

    #[test]
    fn a_digest_lists_every_message_with_a_link() {
        let messages = [
            message("Neue Aufgabe: Prüfen"),
            message("Neue Aufgabe: Buchen"),
        ];
        assert_eq!(subject(&messages[..1]), "Neue Aufgabe: Prüfen");
        assert_eq!(subject(&messages), "2 Neuigkeiten in flowy");
        let text = digest_text(&messages, "https://flowy.example");
        assert!(text.contains("• Neue Aufgabe: Buchen\n  Urlaubsantrag · gestartet von Ada\n  https://flowy.example/#tasks"));
        assert!(text.contains("Mehr → Benachrichtigungen"));
    }
}
