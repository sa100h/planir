use std::sync::{Arc, Mutex};
use axum::extract::Request;
use axum::response::IntoResponse;
use axum::Router;
use chrono::{TimeZone, Utc};

#[tokio::test]
async fn debug_multistatus_parse() {
    let start = Utc.with_ymd_and_hms(2026, 1, 1, 10, 0, 0).unwrap();
    let mut multistatus = String::from(
        r#"<?xml version="1.0" encoding="utf-8" ?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">"#,
    );
    for i in 0..5 {
        let day = i / 48;
        let hour = 8 + (i % 48) / 2;
        let dtstart = start + chrono::Duration::days(day as i64) + chrono::Duration::hours(hour as i64 - 10);
        let dtend = dtstart + chrono::Duration::minutes(30);
        multistatus.push_str(&format!(
            r#"<D:response>
  <D:href>/tasks/event-{i}.ics</D:href>
  <D:propstat><D:prop>
    <C:calendar-data>BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//planner test//EN\r\nBEGIN:VEVENT\r\nUID:event-{i}\r\nDTSTART:{}\r\nDTEND:{}\r\nSUMMARY:Слот {}\r\nEND:VEVENT\r\nEND:VCALENDAR</C:calendar-data>
    <D:getetag>"etag-{i}"</D:getetag>
  </D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
</D:response>"#,
            dtstart.format("%Y%m%dT%H%M%SZ"),
            dtend.format("%Y%m%dT%H%M%SZ"),
            i
        ));
    }
    multistatus.push_str("</D:multistatus>");
    println!("=== XML len: {} ===", multistatus.len());
    // Print first 2000 chars to inspect
    println!("{}", &multistatus[..multistatus.len().min(2000)]);
    // Try to parse it with xmltree
    let parsed = xmltree::Element::parse(std::io::Cursor::new(multistatus.as_bytes()));
    match parsed {
        Ok(el) => println!("=== Parsed OK, children: {} ===", el.children.len()),
        Err(e) => println!("=== PARSE ERROR: {e} ==="),
    }
}
