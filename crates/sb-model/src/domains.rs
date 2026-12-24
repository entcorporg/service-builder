//! The domains of a project: named groups of services and topics, drawn as frames on the canvas. They say how the
//! architecture is cut and change nothing in the generated code.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Project;

/// A named group of services and topics (`Auth`, `Workspace`...). A service that works between two domains is in both:
/// `Accounts` in the domains `Auth` and `Workspace` is drawn where the two frames meet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Domain {
    pub name: String,
    #[serde(default)]
    pub services: Vec<String>,
    /// Topics placed by hand. A topic that no domain names follows the services that produce it (or, when nobody produces
    /// it, those that consume it): it is only worth naming to put it somewhere else.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<String>,
}

impl Project {
    /// The domains (by index) the service is in.
    pub fn domains_of_service(&self, name: &str) -> Vec<usize> {
        self.domains_where(|d| d.services.iter().any(|s| s == name))
    }

    /// The domains that name the topic themselves.
    pub fn domains_naming_topic(&self, name: &str) -> Vec<usize> {
        self.domains_where(|d| d.topics.iter().any(|t| t == name))
    }

    /// The domains (by index) the topic is in: those that name it, or those of its producers, or, when it has no
    /// producer, those of its consumers.
    pub fn domains_of_topic(&self, name: &str) -> Vec<usize> {
        let named = self.domains_naming_topic(name);
        if !named.is_empty() {
            return named;
        }
        let producers = self
            .topics
            .iter()
            .find(|t| t.name == name)
            .map_or(&[][..], |t| &t.producers);
        if producers.is_empty() {
            self.domains_where(|d| {
                self.services.iter().any(|s| {
                    s.consumers.iter().any(|c| c.topic == name) && d.services.contains(&s.name)
                })
            })
        } else {
            self.domains_where(|d| producers.iter().any(|s| d.services.contains(s)))
        }
    }

    fn domains_where(&self, test: impl Fn(&Domain) -> bool) -> Vec<usize> {
        (0..self.domains.len())
            .filter(|i| test(&self.domains[*i]))
            .collect()
    }

    /// Puts the service in the domain, or takes it out.
    pub fn set_service_domain(&mut self, domain: usize, service: &str, on: bool) {
        if let Some(d) = self.domains.get_mut(domain) {
            put(&mut d.services, service, on);
        }
    }

    /// Puts the topic in the domain, or takes it out. The other domains it was in by its producers are kept: what was
    /// implied is written down first. A topic taken out of the last one that names it follows its producers again.
    pub fn set_topic_domain(&mut self, domain: usize, topic: &str, on: bool) {
        for i in self.domains_of_topic(topic) {
            put(&mut self.domains[i].topics, topic, true);
        }
        if let Some(d) = self.domains.get_mut(domain) {
            put(&mut d.topics, topic, on);
        }
    }

    /// Takes a service that is gone out of every domain.
    pub fn forget_service_domains(&mut self, name: &str) {
        for d in &mut self.domains {
            d.services.retain(|s| s != name);
        }
    }

    /// Takes a topic that is gone out of every domain.
    pub fn forget_topic_domains(&mut self, name: &str) {
        for d in &mut self.domains {
            d.topics.retain(|t| t != name);
        }
    }
}

fn put(list: &mut Vec<String>, name: &str, on: bool) {
    if !on {
        list.retain(|x| x != name);
    } else if !list.iter().any(|x| x == name) {
        list.push(name.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain(name: &str, services: &[&str]) -> Domain {
        Domain {
            name: name.into(),
            services: services.iter().map(|s| s.to_string()).collect(),
            topics: vec![],
        }
    }

    #[test]
    fn a_service_may_be_in_two_domains_and_a_topic_follows_its_producers() {
        let mut p = crate::sample::orders();
        p.domains = vec![
            domain("Sales", &["Orders", "Payments"]),
            domain("Money", &["Payments", "Notifications"]),
        ];
        assert_eq!(p.domains_of_service("Orders"), [0]);
        assert_eq!(p.domains_of_service("Payments"), [0, 1]);
        assert_eq!(p.domains_of_service("Nobody"), [0; 0]);
        assert_eq!(p.domains_of_topic("orders.created"), [0]);
        assert_eq!(p.domains_of_topic("payments.failed"), [0, 1]);

        // Nobody produces it: it goes with who listens to it (Payments).
        let t = p.topics.iter_mut().find(|t| t.name == "orders.created");
        t.unwrap().producers.clear();
        assert_eq!(p.domains_of_topic("orders.created"), [0, 1]);

        // Taken out of one domain, it stays in the other; out of all of them, it follows its producers again.
        p.set_topic_domain(0, "payments.failed", false);
        assert_eq!(p.domains_of_topic("payments.failed"), [1]);
        assert_eq!(p.domains[1].topics, ["payments.failed"]);
        p.set_topic_domain(1, "payments.failed", false);
        assert_eq!(p.domains_of_topic("payments.failed"), [0, 1]);
    }

    #[test]
    fn a_project_without_domains_is_written_as_before() {
        let p = crate::sample::orders();
        let json = serde_json::to_value(&p).unwrap();
        assert!(json.get("domains").is_none());
        let back: Project = serde_json::from_value(json).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn what_a_domain_names_must_exist() {
        let mut p = crate::sample::orders();
        p.domains = vec![
            domain("Sales", &["Orders"]),
            domain("Sales", &["Nobody"]),
            domain(" ", &[]),
        ];
        p.domains[0].topics = vec!["no.topic".into()];
        let found: Vec<(String, String)> = crate::validate(&p)
            .into_iter()
            .filter(|d| d.code.contains("DOMAIN"))
            .map(|d| (d.code, d.path))
            .collect();
        let want = [
            ("W_DOMAIN_MEMBER", "/domains/0/topics/0"),
            ("W_DUPLICATE_DOMAIN", "/domains/1/name"),
            ("W_DOMAIN_MEMBER", "/domains/1/services/0"),
            ("W_DOMAIN_NAME", "/domains/2/name"),
        ];
        assert_eq!(found.len(), want.len(), "{found:?}");
        for (code, path) in want {
            assert!(
                found.iter().any(|(c, p)| c == code && p == path),
                "{code} {path}: {found:?}"
            );
        }
    }
}
