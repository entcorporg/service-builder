use anyhow::{Context, Result};
use lettre::{
    Address, Message,
    address::AddressError,
    message::{Mailbox, MultiPart, SinglePart},
};
use uuid::Uuid;

/// Message MIME construit et prêt à être signé puis livré.
pub struct OutgoingMessage {
    /// Bytes bruts RFC 5322 (avec DKIM-Signature préfixé ensuite)
    pub raw: Vec<u8>,
    /// Message-ID unique pour le suivi en BDD et corrélation des bounces
    /// Format : `<uuid@domain>`
    pub message_id: String,
}

/// `InvalidAddress::role` de l'adresse à qui le mail est envoyé.
pub const RECIPIENT: &str = "destinataire";

/// Une adresse de l'événement n'en est pas une : une nouvelle tentative n'y changera rien. La valeur n'est pas répétée
/// ici (l'erreur est journalisée et gardée) ; le mail en file la porte.
#[derive(Debug)]
pub struct InvalidAddress {
    /// `RECIPIENT` ou `Reply-To`.
    pub role: &'static str,
    cause: AddressError,
}

impl std::fmt::Display for InvalidAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "adresse {} invalide : {}", self.role, self.cause)
    }
}

impl std::error::Error for InvalidAddress {}

fn address(role: &'static str, value: &str) -> Result<Address, InvalidAddress> {
    value
        .trim()
        .parse()
        .map_err(|cause| InvalidAddress { role, cause })
}

/// Construit un message MIME multipart/alternative (HTML + texte).
///
/// # Paramètres
/// - `from_email` / `from_name` : expéditeur
/// - `to_email` / `to_name`   : destinataire
/// - `reply_to`               : adresse de réponse, si différente de l'expéditeur
///   (retard signalé : adresse professionnelle du patron — voir
///   `services::companies`, monolithe)
/// - `subject`                : sujet
/// - `html` / `text`          : corps (Tera déjà rendu)
/// - `dkim_domain`            : utilisé pour générer le Message-ID
#[allow(clippy::too_many_arguments)]
pub fn build(
    from_email: &str,
    from_name: &str,
    to_email: &str,
    to_name: Option<&str>,
    reply_to: Option<&str>,
    subject: &str,
    html: &str,
    text: &str,
    dkim_domain: &str,
) -> Result<OutgoingMessage> {
    let message_id = format!("<{}@{}>", Uuid::new_v4(), dkim_domain);

    let from_addr: Address = from_email.parse().context("adresse expéditeur invalide")?;
    let to_addr: Address = address(RECIPIENT, to_email)?;

    let from_box = Mailbox::new(Some(from_name.to_string()), from_addr);
    let to_box = Mailbox::new(to_name.map(|s| s.to_string()), to_addr);

    let mut builder = Message::builder()
        .from(from_box)
        .to(to_box)
        .subject(subject)
        .message_id(Some(message_id.clone()));

    if let Some(reply_to) = reply_to {
        let reply_to_addr: Address = address("Reply-To", reply_to)?;
        builder = builder.reply_to(Mailbox::new(None, reply_to_addr));
    }

    let msg = builder
        .multipart(
            MultiPart::alternative()
                .singlepart(SinglePart::plain(text.to_string()))
                .singlepart(SinglePart::html(html.to_string())),
        )
        .context("construction du message MIME échouée")?;

    let raw = msg.formatted();

    Ok(OutgoingMessage { raw, message_id })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(recipient: &str, reply_to: Option<&str>) -> Result<OutgoingMessage> {
        build("a@b.fr", "A", recipient, None, reply_to, "s", "<p>h</p>", "t", "b.fr")
    }

    #[test]
    fn a_malformed_address_of_the_event_says_which_one_it_is() {
        for bad in ["b029f61c1bdf2460", "", "a@b..fr", "a,b@c.fr"] {
            let e = to(bad, None).err().unwrap();
            assert_eq!(e.downcast_ref::<InvalidAddress>().unwrap().role, "destinataire", "{bad}");
            assert!(e.to_string().starts_with("adresse destinataire invalide : "), "{e}");
        }
        let e = to("a@b.fr", Some("nobody")).err().unwrap();
        assert_eq!(e.downcast_ref::<InvalidAddress>().unwrap().role, "Reply-To");
        assert!(to("a@b.fr", Some(" c@d.fr ")).is_ok());
    }

    /// La règle de champ `email` des API et ce service ont la même exigence : une adresse acceptée à la saisie part.
    #[test]
    fn an_address_the_field_rule_accepts_is_one_this_service_can_send_to() {
        let long = format!("{}@{}.fr", "a".repeat(64), "b".repeat(63));
        for good in [
            "a@b.fr",
            "jean.o'neil+tag@mail.my-shop.co.uk",
            "!#$%&'*+-/=?^_`{|}~@b.fr",
            "a_b@1and1.fr",
            "rené@société.fr",
            long.as_str(),
        ] {
            assert!(eda_runtime::validation::email("email", good).is_ok(), "{good}");
            assert!(to(good, None).is_ok(), "{good}");
        }
        for bad in ["b029f61c1bdf2460", "a@b..fr", "a,b@c.fr", "a..b@c.fr", "a@-b.fr", "a@b_c.fr", "a b@c.fr"] {
            assert!(eda_runtime::validation::email("email", bad).is_err(), "{bad}");
        }
    }

    /// Retard signalé : le client final répond directement au patron
    /// (adresse professionnelle), pas à l'adresse technique d'expédition.
    #[test]
    fn reply_to_header_is_set_when_provided() {
        let msg = build(
            "notifications@example.com",
            "Dupont Plomberie via Example",
            "client@exemple.fr",
            None,
            Some("contact@dupont-plomberie.fr"),
            "Retard signalé",
            "<p>html</p>",
            "text",
            "example.com",
        )
        .unwrap();
        let raw = String::from_utf8(msg.raw).unwrap();
        assert!(raw.contains("Reply-To: contact@dupont-plomberie.fr"));
    }

    /// Sans adresse professionnelle connue : pas d'en-tête `Reply-To` du
    /// tout, jamais une valeur devinée.
    #[test]
    fn reply_to_header_is_absent_without_a_contact_email() {
        let msg = build(
            "notifications@example.com",
            "Example",
            "client@exemple.fr",
            None,
            None,
            "Bienvenue",
            "<p>html</p>",
            "text",
            "example.com",
        )
        .unwrap();
        let raw = String::from_utf8(msg.raw).unwrap();
        assert!(!raw.contains("Reply-To"));
    }
}
