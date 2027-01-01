use std::path::Path;

use super::super::super::stand_in::Google as StandIn;
use super::super::tests::{folder, google, key, Goes, Line, APP};
use super::*;

/// The first bytes of a PNG of this size, which are all that is read here.
fn png(size: [u32; 2], fill: u8) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(size.iter().flat_map(|side| side.to_be_bytes()));
    bytes.extend([8, 2, 0, 0, 0]);
    bytes.extend([fill; 300]);
    bytes
}

struct Drawn(Page, PathBuf);

impl Drop for Drawn {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

fn write(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn page(name: &str) -> Drawn {
    let folder = folder(name);
    let jpeg = [&[0xff, 0xd8, 0xff, 0xe0][..], &[5; 400]].concat();
    let page = Page {
        title: "Kart Town".to_owned(),
        short: "Race your friends.".to_owned(),
        full: "  Race.\r\nWin.\n".to_owned(),
        contact: "help@example.com".to_owned(),
        website: String::new(),
        icon: Some(write(&folder, "icon.png", &png([512, 512], 1))),
        banner: Some(write(&folder, "banner.png", &png([1024, 500], 2))),
        screenshots: vec![
            write(&folder, "1.png", &png([1920, 1080], 3)),
            write(&folder, "2.jpg", &jpeg),
        ],
    };
    Drawn(page, folder)
}

fn put_over(line: &Line, page: &Page, known: &Known, how: How) -> Result<Sent, Refused> {
    line.run(|job| put(&key(), APP, page, known, how, job))
}

fn put_well(google: &StandIn, page: &Page, known: &Known) -> Result<Sent, Refused> {
    put_over(&Line::good(google), page, known, How::default())
}

fn is_full(google: &StandIn, page: &Page) -> bool {
    let shelf = google.shelf(APP);
    let count = |kind: &str| {
        let all = shelf.images.get(&format!("en-GB/{kind}"));
        all.map_or(0, Vec::len)
    };
    let counts = [
        count("icon"),
        count("featureGraphic"),
        count("phoneScreenshots"),
    ];
    counts == [1, 1, page.screenshots.len()]
        && shelf.listings["en-GB"]["title"] == *page.title
        && shelf.listings["en-GB"]["fullDescription"] == "Race.\nWin."
        && shelf.contact["contactEmail"] == page.contact
}

#[test]
fn a_page_is_sent_once_and_then_only_what_changed() {
    let (google, mut page) = (google(), page("page-well"));
    let line = Line::good(&google);
    let sent = put_over(&line, &page.0, &Known::default(), How::default()).unwrap();
    assert_eq!(sent.language, "en-GB");
    assert_eq!(sent.changed, Field::ALL[..7]);
    assert!(is_full(&google, &page.0) && !google.has_open_edit());
    let said = line.said.lock().unwrap();
    assert!(said.windows(2).all(|two| two[0].1 <= two[1].1), "{said:?}");

    // What was sent is written down and read again.
    let known = Known::read(&format!("# a note\n{}", sent.known.to_text()));
    assert_eq!(known, sent.known);
    let taken = google.bytes_taken();
    let again = put_well(&google, &page.0, &known).unwrap();
    assert!(again.changed.is_empty());
    page.0.short = "Race everybody.".to_owned();
    let again = put_well(&google, &page.0, &known).unwrap();
    assert_eq!(again.changed, [Field::Short]);
    assert_eq!(google.bytes_taken(), taken, "no picture goes twice");

    // Fewer screenshots take the place of more.
    page.0.screenshots.remove(0);
    let again = put_well(&google, &page.0, &again.known).unwrap();
    assert_eq!(again.changed, [Field::Screenshots]);
    assert!(is_full(&google, &page.0));
}

#[test]
fn what_somebody_else_put_there_stays_until_the_developer_says_so() {
    let (google, page) = (google(), page("page-others"));
    google.change_shelf(APP, |shelf| {
        let listing = json!({
            "language": "en-GB", "title": "Kart Town", "shortDescription": "By hand.",
            "fullDescription": "", "video": "https://example.com/film",
        });
        shelf.listings.insert("en-GB".to_owned(), listing);
        let banner = vec![png([1024, 500], 9)];
        shelf
            .images
            .insert("en-GB/featureGraphic".to_owned(), banner);
        shelf.contact.insert(
            "contactWebsite".to_owned(),
            "https://example.com".to_owned(),
        );
    });
    let refused = put_well(&google, &page.0, &Known::default()).unwrap_err();
    assert_eq!(refused.kind, Kind::Differs);
    let why = &refused.fault.why;
    assert!(
        why.contains("another short description and banner already"),
        "{why}"
    );
    assert!(google.shelf(APP).contact.len() == 1 && google.bytes_taken() == 0);

    let replaces = How {
        replaces: true,
        ..How::default()
    };
    let line = Line::good(&google);
    let sent = put_over(&line, &page.0, &Known::default(), replaces).unwrap();
    assert!(!sent.changed.contains(&Field::Title));
    assert!(is_full(&google, &page.0));
    // What the developer gave nothing for is as it was.
    let shelf = google.shelf(APP);
    assert_eq!(shelf.listings["en-GB"]["video"], "https://example.com/film");
    assert_eq!(shelf.contact["contactWebsite"], "https://example.com");

    // Changed in Play Console after it was sent from here, it is somebody else's again.
    google.change_shelf(APP, |shelf| {
        shelf.listings.get_mut("en-GB").unwrap()["shortDescription"] = json!("By hand.");
    });
    let refused = put_well(&google, &page.0, &sent.known).unwrap_err();
    assert_eq!(refused.kind, Kind::Differs);
}

#[test]
fn a_stop_or_a_lost_connection_anywhere_leaves_the_page_whole() {
    let page = page("page-lost");
    let calls = {
        let google = google();
        let line = Line::good(&google);
        put_over(&line, &page.0, &Known::default(), How::default()).unwrap();
        line.calls()
    };
    for at in 0..calls {
        let google = google();
        let line = Line::new(&google, at, 1, Goes::Stopped);
        let done = put_over(&line, &page.0, &Known::default(), How::default());
        assert!(!google.has_open_edit(), "{at}");
        match done {
            Ok(_) => assert_eq!(at, calls - 1),
            Err(refused) => {
                assert_eq!(refused.kind, Kind::Stopped, "{at}: {refused:?}");
                let shelf = google.shelf(APP);
                assert!(shelf.listings.is_empty() && shelf.images.is_empty());
            }
        }
        for goes in [Goes::Lost, Goes::Unheard, Goes::Broken] {
            let google = self::google();
            let line = Line::new(&google, at.max(1), 2, goes);
            let done = put_over(&line, &page.0, &Known::default(), How::default());
            assert!(done.is_ok(), "{goes:?} at {at}: {done:?}");
            assert!(is_full(&google, &page.0), "{goes:?} at {at}");
        }
    }
}

#[test]
fn a_page_under_review_or_turned_down_is_sent_as_a_release_is() {
    let (google, page) = (google(), page("page-review"));
    google.change_shelf(APP, |shelf| shelf.is_in_review = true);
    let refused = put_well(&google, &page.0, &Known::default()).unwrap_err();
    assert_eq!(refused.kind, Kind::InReview);
    let anew = How {
        anew: true,
        ..How::default()
    };
    put_over(&Line::good(&google), &page.0, &Known::default(), anew).unwrap();
    assert_eq!(google.shelf(APP).reviews_begun_anew, 1);
    google.change_shelf(APP, |shelf| {
        *shelf = Default::default();
        shelf.is_turned_down = true;
    });
    let sent = put_well(&google, &page.0, &Known::default()).unwrap();
    assert_eq!(sent.left, Left::SendForReview);
}

#[test]
fn what_google_would_not_take_is_said_before_anything_is_sent() {
    let (google, mut page) = (google(), page("page-long"));
    page.0.title = "K".repeat(31);
    let line = Line::good(&google);
    let refused = put_over(&line, &page.0, &Known::default(), How::default()).unwrap_err();
    assert!(refused.fault.why.contains("31 characters"), "{refused:?}");
    assert_eq!(line.calls(), 0);
    page.0.title = "Kart Town".to_owned();
    let text = write(&page.1, "icon.png", b"a text");
    page.0.icon = Some(text);
    let refused = put_well(&google, &page.0, &Known::default()).unwrap_err();
    assert!(refused.fault.why.contains("no PNG"), "{refused:?}");
    assert!(google.shelf(APP).listings.is_empty());
}
