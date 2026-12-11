use super::*;
#[test]
fn flight_needs_the_servers_permission() {
    let mut flight = Flight::default();
    flight.toggle();
    assert!(
        !flight.active,
        "nothing is permitted until the server says so"
    );
    flight.permit(true);
    assert!(!flight.active, "a permission alone starts no flight");
    flight.toggle();
    assert!(flight.active);
    flight.toggle();
    assert!(!flight.active);
    flight.toggle();
    // The server takes the permission back in the air: the flight ends and R does nothing.
    flight.permit(false);
    assert!(!flight.active);
    flight.toggle();
    assert!(!flight.active);
}
