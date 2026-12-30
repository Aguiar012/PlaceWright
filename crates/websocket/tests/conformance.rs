//! A WebSocket through the relay passes the checks every transport passes.

mod world;

macro_rules! through_the_relay {
    ($($check:ident,)*) => {
        $(
            #[test]
            fn $check() {
                // The relay and the proxy run until the check is over.
                let (pair, _world) = world::pair();
                placewright_transport::conformance::$check(pair);
            }
        )*
    };
}

placewright_transport::transport_checks!([through_the_relay]);
