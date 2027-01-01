//! What Google answers, turned into what to do next. Its documentation names one of these
//! reasons, [`CHANGES_ALREADY_IN_REVIEW`](https://developers.google.com/android-publisher/api-ref/rest/v3/edits/commit#changesinreviewbehaviortype);
//! the others are told by words that are known from public reports of them. What is not known
//! is said in Google's own.

use super::super::service::{is_no_app, message, reason, Google, Of};
use super::{Kind, Refused};
use crate::asks::{Asks, Reply};
use crate::Fault;

/// Google's words, and its reason, in small letters.
fn words(reply: &Reply) -> String {
    format!("{} {}", message(reply), reason(reply)).to_ascii_lowercase()
}

/// Whether Google takes only a release that is rolled out by hand, as of an app that was never
/// released.
pub(super) fn wants_draft(reply: &Reply) -> bool {
    words(reply).contains("status draft may be created on draft app")
}

/// Whether Google takes the change only if the developer sends it for review by hand.
pub(super) fn wants_sending(reply: &Reply) -> bool {
    let words = words(reply);
    words.contains("changesnotsentforreview") && words.contains("cannot be sent for review")
}

/// Whether the edit is there no more.
pub(super) fn is_edit_gone(reply: &Reply) -> bool {
    let words = words(reply);
    let gone = ["deleted", "expired", "committed", "invalid", "not found"];
    reply.status == 409
        || (words.contains("edit") && gone.iter().any(|word| words.contains(word)))
            && matches!(reply.status, 400 | 403 | 404 | 410)
}

pub(super) fn read<A: Asks>(google: &Google<A>, reply: &Reply, app: &str) -> Refused {
    let words = words(reply);
    let has = |all: &[&str]| all.iter().any(|one| words.contains(one));
    if has(&["already been used", "versionconflict"]) {
        return Refused::new(
            Kind::Number,
            Fault::new(
                "Build number used already",
                format!(
                    "Google Play has a build of `{app}` with this number, and takes each number \
                     once. Build the game again with a higher one, and send that."
                ),
            ),
        );
    }
    if has(&["existing users to upgrade", "shadowed"]) {
        return Refused::new(
            Kind::Number,
            Fault::new(
                "Build number too low",
                format!(
                    "Those who have `{app}` have a build with a higher number, and would not be \
                     given this one. Build the game again with a higher number, and send that."
                ),
            ),
        );
    }
    if has(&["wrong key", "upload certificate", "upload key"])
        || (has(&["signed with", "signature"]) && has(&["certificate", "fingerprint", "key"]))
    {
        return Fault::new(
            "Signed with another key",
            format!(
                "Google Play knows `{app}` by another key than this build is signed with. Put the \
                 folder of the right key back from your copy, and build again. If that key is \
                 lost, ask Google for a new upload key: in Play Console, on the page App signing."
            ),
        )
        .into();
    }
    if has(&[
        "changes_already_in_review",
        "already have changes in review",
    ]) {
        return Refused::new(
            Kind::InReview,
            Fault::new(
                "Google is looking at an earlier change",
                format!(
                    "Changes to `{app}` that were sent before are still being looked at by Google, \
                     which can take some days. Wait for that and send this then, or send it now: \
                     Google then begins again, with both."
                ),
            ),
        );
    }
    if is_no_app(reply) || (reply.status == 404 && has(&["package", "application"])) {
        return first_by_hand(app);
    }
    if is_edit_gone(reply) {
        return Fault::new(
            "Changed elsewhere meanwhile",
            format!(
                "Something of `{app}` was changed in Play Console, or by another program, while \
                 this was sent, and Google then lets go of what was being sent. Nothing was \
                 released. Send it again, and leave the app alone until it is done."
            ),
        )
        .into();
    }
    google.fault(reply, app, Of::Releases).into()
}

fn first_by_hand(app: &str) -> Refused {
    Refused::new(
        Kind::FirstByHand,
        Fault::warning(
            "The first time is by hand",
            format!(
                "Google Play does not know `{app}` from here yet. It takes the first file of an \
                 app only from you, in Play Console: put it on Internal testing there by hand, \
                 once. After that it is sent from here. If you did that before, compare the app id \
                 with Play Console's."
            ),
        ),
    )
}
