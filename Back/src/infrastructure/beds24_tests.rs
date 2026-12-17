#![allow(clippy::unwrap_used)] // a failure is a test failure

use std::collections::BTreeMap;

use time::macros::date;

use super::*;
use crate::domain::channel_sync::PlatformNight;

fn booking(changes: &Value) -> Option<ManagerBooking> {
    let mut value = json!({
        "id": 42, "roomId": 7, "status": "new", "channel": "booking",
        "arrival": "2027-07-10", "departure": "2027-07-14", "numAdult": 2, "numChild": 1,
        "price": 520.5, "commission": 93.1, "bookingTime": "2027-01-05T09:30:00Z",
        "firstName": "Never", "email": "never@example.test"
    });
    for (name, change) in changes.as_object().unwrap() {
        value[name] = change.clone();
    }
    serde_json::from_value::<Booking>(value).unwrap().read()
}

#[test]
fn f013_s03_a_booking_is_read_with_its_amounts() {
    let read = booking(&json!({})).unwrap();
    assert_eq!(
        read,
        ManagerBooking {
            id: "beds24:42".to_owned(),
            channel: "booking".to_owned(),
            start: date!(2027 - 07 - 10),
            end: date!(2027 - 07 - 14),
            cancelled: false,
            adults: Some(2),
            children: Some(1),
            amount: Some(52_050),
            commission: Some(9_310),
            booked_on: Some(date!(2027 - 01 - 05)),
        }
    );
    assert!(!format!("{read:?}").contains("Never"));

    assert!(
        booking(&json!({ "status": "cancelled" }))
            .unwrap()
            .cancelled
    );
    for other in ["inquiry", "black"] {
        assert_eq!(booking(&json!({ "status": other })), None);
    }
    let bare = booking(&json!({
        "price": 0, "commission": null, "numAdult": 0, "channel": null, "bookingTime": null
    }))
    .unwrap();
    assert_eq!(
        (bare.amount, bare.commission, bare.adults, bare.children),
        (None, None, None, None)
    );
}

#[test]
fn amounts_are_exact() {
    let read = |text: &str| cents(Some(&text.parse().unwrap()));
    assert_eq!(read("13"), Some(1_300));
    assert_eq!(read("0.07"), Some(7));
    assert_eq!(read("129.9"), Some(12_990));
    assert_eq!(read("-5"), None);
    assert_eq!(euros(12_990).to_string(), "129.9");
    assert_eq!(euros(13_000).to_string(), "130.0");
}

#[test]
fn f013_s06_a_platform_without_price_is_closed_alone() {
    let platform = |price_number, price| PlatformNight {
        price_number,
        price,
    };
    let entry = calendar_entry(&NightSpan {
        first: date!(2027 - 07 - 10),
        last: date!(2027 - 07 - 12),
        night: Night {
            closed: false,
            min_nights: 3,
            platforms: BTreeMap::from([
                ("airbnb".to_owned(), platform(1, Some(13_050))),
                ("booking".to_owned(), platform(2, None)),
            ]),
        },
    });
    assert_eq!(
        entry,
        json!({
            "from": "2027-07-10", "to": "2027-07-12", "override": "none", "minStay": 3,
            "price1": 130.5, "price2": null,
            "channels": { "airbnb": { "maxBookings": null }, "booking": { "maxBookings": 0 } }
        })
    );
}

#[test]
fn refusals_are_told_apart() {
    assert_eq!(
        refusal(StatusCode::FORBIDDEN, ""),
        ManagerError::Unauthorized
    );
    assert_eq!(
        refusal(StatusCode::TOO_MANY_REQUESTS, "limit"),
        ManagerError::Unavailable
    );
    assert_eq!(
        refusal(StatusCode::BAD_REQUEST, " room not found "),
        ManagerError::Refused("room not found".to_owned())
    );
    assert_eq!(
        refusal(StatusCode::NOT_FOUND, ""),
        ManagerError::Refused("erreur 404".to_owned())
    );
}

/// Against a real account, on demand: writes one far night, reads it back, then restores it.
/// `BEDS24_REFRESH_TOKEN=… BEDS24_ROOM_ID=… cargo test --lib beds24_contract -- --ignored`
#[tokio::test]
#[ignore = "needs a Beds24 account"]
async fn beds24_contract() {
    let beds24 = Beds24::new(&Beds24Config {
        refresh_token: Secret::new(std::env::var("BEDS24_REFRESH_TOKEN").unwrap()),
        room_id: std::env::var("BEDS24_ROOM_ID").unwrap().parse().unwrap(),
        base_url: "https://beds24.com/api/v2".to_owned(),
    })
    .unwrap();
    let today = time::OffsetDateTime::now_utc().date();
    beds24.bookings(today).await.unwrap();

    let first = today + time::Duration::days(700);
    let last = first + time::Duration::days(1);
    let span = |closed, price| NightSpan {
        first,
        last,
        night: Night {
            closed,
            min_nights: 5,
            platforms: BTreeMap::from([(
                "booking".to_owned(),
                PlatformNight {
                    price_number: 2,
                    price,
                },
            )]),
        },
    };
    let read = format!(
        "inventory/rooms/calendar?roomId={}&startDate={first}&endDate={}&includePrices=true\
         &includeMinStay=true&includeOverride=true&includeChannels=true",
        beds24.room_id,
        last + time::Duration::days(1)
    );
    beds24.push(&[span(true, None)]).await.unwrap();
    let closed: Value = beds24.call(Method::GET, &read, None).await.unwrap();
    beds24.push(&[span(false, Some(12_345))]).await.unwrap();
    let open: Value = beds24.call(Method::GET, &read, None).await.unwrap();
    // To compare by eye: two nights only, then nothing on the third.
    eprintln!("closed: {closed:#}\nopen: {open:#}");
    assert!(closed.to_string().contains("blackout"));
    assert!(open.to_string().contains("123.45"));
    let body = json!([{ "roomId": beds24.room_id, "calendar": [{
        "from": first, "to": last, "override": "none", "minStay": null, "price2": null,
        "channels": { "booking": { "maxBookings": null } }
    }] }]);
    let _: Vec<Posted> = beds24
        .call(Method::POST, "inventory/rooms/calendar", Some(&body))
        .await
        .unwrap();
}
