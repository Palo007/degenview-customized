use super::*;

#[test]
fn messages_are_their_english_text() {
    assert_eq!(tr!("Hello"), "Hello");
    assert_eq!(tr!("{a} x", a = 1), "1 x");
    assert_eq!(tr_c!("ctx", "{a} y", a = 2), "2 y");
    assert_eq!(tr_noop!("Static").text(), "Static");
}

#[test]
fn counted_messages_pick_one_or_other() {
    assert_eq!(tr_n!(1, "One alert", "{count} alerts"), "One alert");
    assert_eq!(tr_n!(2, "One alert", "{count} alerts"), "2 alerts");
    assert_eq!(tr_n!(0, "{count} alert", "{count} alerts"), "0 alerts");
}

#[test]
fn lists_join_in_english() {
    assert_eq!(join_list(&["Mon", "Tue", "Wed"]), "Mon, Tue, and Wed");
    assert_eq!(join_list(&["Mon", "Tue"]), "Mon and Tue");
    assert_eq!(join_list(&["Mon"]), "Mon");
    assert_eq!(join_sentences(&["A.", "B."]), "A. B.");
}

#[test]
fn dates_are_english() {
    assert_eq!(datetime::date(2026, 10, 9), "Oct 9, 2026");
    assert_eq!(datetime::month_day(2026, 9, 27), "Sep 27");
    assert_eq!(datetime::month_year_short(2026, 10), "Oct 2026");
    assert_eq!(datetime::date(2026, 2, 31), "2026-02-31");
    assert_eq!(datetime::date(2026, 13, 1), "2026-13-01");
}
