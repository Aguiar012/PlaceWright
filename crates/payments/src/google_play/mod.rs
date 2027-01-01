//! Google Play's own billing, which sells in the app a game is on Android, and nowhere else.
//!
//! The app shows Google's screen and gets a token for the purchase. In a hosted game the
//! server asks Google about the token with the key of a service account of the developer's,
//! and consumes the purchase ([`teller`]). A game played alone has no server that may hold
//! that key: what it believes is Google's signature on the purchase ([`alone`]), and the app
//! consumes it. [`catalog`] puts what the game sells in Google Play.
//!
//! All of it is as Google's public documentation says. No purchase has been tried with Google.

pub(crate) mod alone;
pub mod catalog;
mod service;
pub mod stand_in;
mod teller;

use placewright_roles::{hex, Begun, Bill, Goods, OrderId, Platform};
use sha2::{Digest, Sha256};

use crate::asks::Asks;
use crate::{Fault, Field, FromFile, Provider, Sends, Settings, Step, Teller, Use};

pub use alone::handed;

const APP_ID: &str = "app-id";
const SERVICE_ACCOUNT: &str = "service-account";
const LICENCE_KEY: &str = "licence-key";

/// The most characters of an app's id.
const LONGEST_APP_ID: usize = 150;

pub struct GooglePlay;

/// The ids of the apps the game is, as the developer gave them.
fn apps(settings: &Settings) -> Vec<String> {
    let given = settings.get(APP_ID).map_or("", String::as_str);
    given.split(',').map(|app| app.trim().to_owned()).collect()
}

fn check_apps(text: &str) -> Result<(), String> {
    let is_part = |part: &str| {
        part.starts_with(|first: char| first.is_ascii_alphabetic())
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    let is_app =
        |app: &str| app.len() <= LONGEST_APP_ID && app.contains('.') && app.split('.').all(is_part);
    match text.split(',').all(|app| is_app(app.trim())) {
        true => Ok(()),
        false => Err(
            "must be the app's id in Google Play, as com.studio.mygame, or several with \
                      commas between them"
                .to_owned(),
        ),
    }
}

impl Provider for GooglePlay {
    fn name(&self) -> &'static str {
        "google-play"
    }

    fn title(&self) -> &'static str {
        "Google Play"
    }

    fn fields(&self) -> &'static [Field] {
        &[
            Field {
                key: APP_ID,
                label: "Google Play app id",
                hint: "com.studio.mygame",
                help: "The id of your app in Google Play. If the single-player game and the \
                       client are two apps there, give both ids with a comma between them.",
                choices: &[],
                needed: &[Use::Hosted, Use::Alone],
                secret: false,
                check: check_apps,
            },
            Field {
                key: SERVICE_ACCOUNT,
                label: "Google service account key",
                hint: "{\"type\": \"service_account\", ...",
                help: "The JSON file Google gives you for a key of your \
                       service account. Whoever has it can see and refund your game's orders, \
                       so only your servers are given it: no player's files hold it, and nor \
                       does the project file.",
                choices: &[],
                needed: &[Use::Hosted],
                secret: true,
                check: |text| service::Account::read(text).map(drop),
            },
            Field {
                key: LICENCE_KEY,
                label: "Google Play licence key",
                hint: "MIIBIjANBgkqhkiG9w0BAQ...",
                help: "The app's public key, which the single-player game tells a real purchase \
                       from a made-up one by: in Play Console, on the app's Monetization setup \
                       page, under Licensing. It is no secret.",
                choices: &[],
                needed: &[Use::Alone],
                secret: false,
                check: |text| alone::Licences::read(text).map(drop),
            },
        ]
    }

    fn platforms(&self) -> &'static [Platform] {
        &[Platform::Android]
    }

    /// `product_71` or `pass_71`. Google Play's ids are of small letters, digits, `_` and
    /// `.`, begin with a letter or a digit, and can never be used again.
    fn product(&self, goods: Goods, item: i64) -> Option<String> {
        Some(format!("{}_{item}", goods.name()))
    }

    fn guide(&self) -> &'static [Step] {
        const STEPS: &[Step] = &[
            Step::on(
                "Set up a payments profile for your Google Play developer account, which Google \
                 pays you through.",
                "Read how",
                "https://support.google.com/googleplay/android-developer/answer/3092739",
            ),
            Step::on(
                "In Play Console, create the app and upload the game's bundle to a testing \
                 track. Google lets you sell in it only after that.",
                "Open Play Console",
                "https://play.google.com/console",
            ),
            Step::on(
                "In a Google Cloud project of yours, turn on the Google Play Android Developer \
                 API with Enable.",
                "Open the API",
                "https://console.developers.google.com/apis/api/androidpublisher.googleapis.com/",
            ),
            Step::on(
                "In the same project choose Create service account. Open the account, choose \
                 Keys, Add key, Create new key and JSON, and keep the file that downloads to \
                 yourself.",
                "Open service accounts",
                "https://console.cloud.google.com/iam-admin/serviceaccounts",
            ),
            Step::on(
                "In Play Console choose Invite new users and give the service account's email \
                 address. Give it \"View financial data, orders, and cancellation survey \
                 responses\", \"Manage orders and subscriptions\" and, to send your products \
                 there, \"Manage store presence\".",
                "Open users and permissions",
                "https://play.google.com/console/users-and-permissions",
            ),
            Step::plain("Choose the JSON file below."),
            Step::on(
                "For the single-player game, copy the licence key under Licensing on the app's \
                 Monetization setup page.",
                "Open Play Console",
                "https://play.google.com/console",
            ),
            Step::plain(
                "Make no promo codes for your products and do not feature them in the store: \
                 what is bought outside the game is not given in it, and Google refunds it.",
            ),
        ];
        STEPS
    }

    fn key_file(&self, key: &str) -> Option<FromFile> {
        (key == SERVICE_ACCOUNT).then_some(FromFile {
            ending: "json",
            read: service::Account::short,
        })
    }

    fn app_ids(&self) -> Option<&'static str> {
        Some(APP_ID)
    }

    fn sends(&self) -> Option<Sends> {
        Some(catalog::send)
    }

    fn check(&self, settings: &Settings, asks: &dyn Asks) -> Result<String, Fault> {
        if !settings.contains_key(SERVICE_ACCOUNT) {
            return Ok(
                "The licence key is a key of the right kind. Google cannot be asked \
                       whether it is this app's: compare it with Play Console's."
                    .to_owned(),
            );
        }
        let mut google = service::Google::new(settings, asks)?;
        let apps = apps(settings);
        for app in &apps {
            google.sees_purchases(app)?;
        }
        Ok(format!(
            "Google Play knows your service account, and it may see the purchases in {}. Whether \
             it may also finish them, for which it needs \"Manage orders and subscriptions\", \
             shows at the first purchase.",
            apps.join(" and ")
        ))
    }

    fn serves(&self, _: Use) -> Result<(), &'static str> {
        Ok(())
    }

    /// Any: players are asked Google Play's own price, in their own currency.
    fn takes(&self, _: &str) -> bool {
        true
    }

    fn open(&self, settings: &Settings, asks: Box<dyn Asks>) -> Box<dyn Teller> {
        Box::new(teller::Hosted::new(settings, asks))
    }

    fn open_alone(&self, settings: &Settings) -> Option<Result<Box<dyn Teller>, String>> {
        Some(alone::Alone::new(settings).map(|teller| Box::new(teller) as Box<dyn Teller>))
    }
}

/// What Google keeps with a purchase of who made it, which tells nothing of who they are:
/// Google blocks a purchase with an email address or the like in it. 64 characters at most.
fn account_of(id: &OrderId) -> String {
    let name = format!("placewright/{}/{}", id.game.0, id.user);
    hex::encode(&Sha256::digest(name)[..16])
}

/// What the app is to have Google sell for an order. Nothing is asked of Google yet.
fn begin(bill: &Bill) -> Result<Begun, String> {
    let product = GooglePlay.product(bill.goods, bill.item);
    Ok(Begun::Store {
        product: product.ok_or("Google Play sells nothing of the kind")?,
        account: account_of(&bill.order),
    })
}

/// What a purchase says it is of.
struct Tags<'a> {
    product: &'a str,
    account: &'a str,
    order: &'a str,
}

impl Tags<'_> {
    /// Whether it is the purchase of this order: why not, if it is not.
    fn are_of(&self, id: &OrderId, product: &str) -> Result<(), String> {
        let why = if self.account.is_empty() && self.order.is_empty() {
            "the purchase names no order: it was made outside the game, as with a promo code. It \
             is not given, and Google refunds it after 3 days"
        } else if self.order != id.unique {
            "the purchase is of another order"
        } else if self.account != account_of(id) {
            "the purchase is of another player"
        } else if product.is_empty() || self.product != product {
            "the purchase is of another product"
        } else {
            return Ok(());
        };
        Err(why.to_owned())
    }
}

/// Why several bought at once are not given. The game is told of one.
fn too_many(quantity: u64) -> String {
    format!(
        "{quantity} were bought at once, and a game can be given one. Google refunds it after 3 \
         days: turn multi-quantity off for the product in Play Console"
    )
}

#[cfg(test)]
mod tests;
