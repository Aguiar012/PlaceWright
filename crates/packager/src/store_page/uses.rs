//! What a game does with what it knows of its players, by its project and its scripts. The
//! privacy policy and the answers for a store are made from this alone.

use std::collections::BTreeSet;

use placewright_pack::Logins;
use placewright_payments::Use;

use super::Keeps;
use crate::project::Project;
use crate::purchases;
use crate::report::PlaceReport;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uses {
    /// The game's name, and who makes it and how they are reached, if that is given.
    pub game: String,
    pub developer: Option<String>,
    pub contact: Option<String>,
    /// Whether it is played alone, and on a server.
    pub alone: bool,
    pub online: bool,
    /// Whether each of those is an app for Android.
    pub app_alone: bool,
    pub app_online: bool,
    pub logins: Logins,
    pub chat: bool,
    pub admin_panel: bool,
    /// Whether players join with what they send in the clear.
    pub plain: bool,
    /// Whether the scripts save anything.
    pub saves: bool,
    /// How players pay where the game is played alone and on a server: each provider's name
    /// and what it is called. Nobody, for a game that sells nothing.
    pub paid_alone: Vec<Seller>,
    pub paid_online: Vec<Seller>,
    /// Whether the scripts send requests over the web, to which hosts as far as is known, and
    /// what, as the developer says.
    pub asks: bool,
    pub hosts: BTreeSet<String>,
    pub sends: Option<String>,
}

/// A provider that players pay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seller {
    pub name: &'static str,
    pub title: &'static str,
}

impl Seller {
    pub fn is_google(&self) -> bool {
        self.name == "google-play"
    }
}

impl Uses {
    pub fn of(project: &Project, reports: &[PlaceReport]) -> Uses {
        let outputs = &project.outputs;
        let (app_alone, app_online) = outputs.for_android();
        let sells = purchases::of_project(reports).sells();
        let sellers = |how: Use| {
            let all = project
                .purchases
                .through()
                .iter()
                .map(|paid| paid.provider());
            let all = all.filter(|one| project.purchases.uses_of(*one, outputs).contains(&how));
            let all = all.filter(|one| sells && one.serves(how).is_ok());
            all.map(|one| Seller {
                name: one.name(),
                title: one.title(),
            })
            .collect()
        };
        let keeps = Keeps::of_all(reports.iter().map(|report| &report.keeps));
        let page = &project.store_page;
        let joins = project.coordinator.as_deref().unwrap_or_default();
        Uses {
            game: project.store_title().trim().to_owned(),
            developer: page.developer.as_ref().map(|name| name.trim().to_owned()),
            contact: page.contact.as_ref().map(|mail| mail.trim().to_owned()),
            alone: outputs.standalone,
            online: outputs.client || outputs.server || outputs.browser,
            app_alone,
            app_online,
            logins: project.logins.clone(),
            chat: project.options.chat,
            admin_panel: project.admin_panel,
            plain: joins.starts_with("http://"),
            saves: keeps.saves || keeps.memory,
            paid_alone: sellers(Use::Alone),
            paid_online: sellers(Use::Hosted),
            asks: !keeps.asks.is_empty(),
            hosts: keeps.hosts,
            sends: page.sends.as_ref().map(|text| text.trim().to_owned()),
        }
    }

    /// Whether players make themselves known by more than a key of their device.
    pub fn has_accounts(&self) -> bool {
        self.logins.steam || self.logins.google || self.logins.email
    }
}
