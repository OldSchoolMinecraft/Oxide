use super::*;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;

const PUBLIC: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 7);
const SHORT: &[Duration] = &[Duration::from_millis(100), Duration::from_millis(200)];
const IP1: &str = "urn:schemas-upnp-org:service:WANIPConnection:1";

/// A router on loopback. What it does is up to the closures given to it.
#[derive(Default)]
struct Router {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Router {
    fn udp(&mut self, answer: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + 'static) -> SocketAddrV4 {
        self.udp_on(Ipv4Addr::LOCALHOST, answer)
    }

    fn udp_on(
        &mut self,
        ip: Ipv4Addr,
        answer: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + 'static,
    ) -> SocketAddrV4 {
        let socket = UdpSocket::bind((ip, 0)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let address = v4(socket.local_addr().unwrap());
        let stop = self.stop.clone();
        self.threads.push(std::thread::spawn(move || {
            let mut buffer = [0; 2048];
            while !stop.load(Ordering::Relaxed) {
                if let Ok((length, from)) = socket.recv_from(&mut buffer)
                    && let Some(answer) = answer(&buffer[..length])
                {
                    let _ = socket.send_to(&answer, from);
                }
            }
        }));
        address
    }

    /// Serves one request at a time; the closure gets all of it and writes what it likes.
    fn tcp(&mut self, answer: impl Fn(&str, &mut TcpStream) + Send + 'static) -> SocketAddrV4 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = v4(listener.local_addr().unwrap());
        let stop = self.stop.clone();
        self.threads.push(std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 4096];
                while !whole(&request) {
                    match stream.read(&mut buffer) {
                        Ok(length) if length > 0 => request.extend_from_slice(&buffer[..length]),
                        _ => break,
                    }
                }
                answer(&String::from_utf8_lossy(&request), &mut stream);
            }
        }));
        address
    }

    fn ssdp(&mut self, location: String) -> SocketAddrV4 {
        self.udp(move |request| {
            assert!(request.starts_with(b"M-SEARCH * HTTP/1.1\r\n"));
            Some(
                format!(
                    "HTTP/1.1 200 OK\r\nCache-Control: max-age=60\r\nLocation: {location}\r\n\r\n"
                )
                .into(),
            )
        })
    }
}

impl Drop for Router {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let ended = thread.join();
            if !std::thread::panicking() {
                ended.unwrap();
            }
        }
    }
}

fn whole(request: &[u8]) -> bool {
    let Some(end) = find(request, b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&request[..end]);
    let length = header(&head, "content-length").map_or(0, |length| length.parse().unwrap());
    request.len() >= end + 4 + length
}

fn v4(address: SocketAddr) -> SocketAddrV4 {
    match address {
        SocketAddr::V4(address) => address,
        SocketAddr::V6(_) => panic!("not IPv4"),
    }
}

fn net(pmp: Option<SocketAddrV4>, ssdp: Option<SocketAddrV4>) -> Net {
    Net {
        pmp,
        local: Ipv4Addr::LOCALHOST,
        ssdp: ssdp.into_iter().collect(),
        trusted: |ip| ip.is_loopback(),
        pmp_waits: SHORT,
        ssdp_waits: SHORT,
        renew_min: Duration::from_millis(50),
        renew_max: Duration::from_millis(50),
        retry: Duration::from_millis(50),
    }
}

fn wait_for(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "no {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

type Log<T> = Arc<Mutex<Vec<T>>>;

/// NAT-PMP that gives `outside`, writing down (inside, wanted, lease) of every mapping request.
fn pmp_router(
    router: &mut Router,
    ip: Ipv4Addr,
    outside: u16,
    log: Log<(u16, u16, u32)>,
) -> SocketAddrV4 {
    router.udp(move |request| match request {
        [0, 0] => Some([&[0, 128, 0, 0, 0, 0, 0, 1][..], &ip.octets()].concat()),
        [0, 1, 0, 0, i1, i2, w1, w2, l1, l2, l3, l4] => {
            let lease = u32::from_be_bytes([*l1, *l2, *l3, *l4]);
            log.lock().unwrap().push((
                u16::from_be_bytes([*i1, *i2]),
                u16::from_be_bytes([*w1, *w2]),
                lease,
            ));
            let outside = if lease == 0 { 0 } else { outside };
            let mut answer = vec![0, 129, 0, 0, 0, 0, 0, 1, *i1, *i2];
            answer.extend(outside.to_be_bytes());
            answer.extend(lease.to_be_bytes());
            Some(answer)
        }
        _ => panic!("malformed request {request:?}"),
    })
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
}

fn fault(stream: &mut TcpStream, code: u32) {
    let body = format!(
        "<s:Envelope><s:Body><s:Fault><detail><UPnPError xmlns=\"urn:x\"><errorCode>{code}</errorCode>\
         </UPnPError></detail></s:Fault></s:Body></s:Envelope>"
    );
    respond(stream, "500 Internal Server Error", &body);
}

fn description(service: &str, control: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><root xmlns=\"urn:schemas-upnp-org:device-1-0\"><device><serviceList>\
         <service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType>\
         <controlURL>/l3f</controlURL></service></serviceList><deviceList><device><serviceList>\
         <!-- <service><serviceType>{IP1}</serviceType><controlURL>/old</controlURL></service> -->\
         <service>\n <serviceType>{service}</serviceType>\n <controlURL>{control}</controlURL>\n\
         <eventSubURL/></service></serviceList></device></deviceList></device></root>"
    )
}

/// The value of an argument in a SOAP request.
fn argument(request: &str, name: &str) -> String {
    element(request.as_bytes(), name).unwrap()
}

/// A UPnP router. `add` says how each AddPortMapping goes, by outside port and lease: 0 is a success.
/// Every action is written down with its outside port.
fn upnp_router(
    router: &mut Router,
    ip: Ipv4Addr,
    service: &'static str,
    add: impl Fn(u16, u32) -> u32 + Send + 'static,
    log: Log<(String, u16)>,
) -> SocketAddrV4 {
    let address = router.tcp(move |request, stream| {
        if request.starts_with("GET /desc/root.xml HTTP/1.1\r\n") {
            return respond(stream, "200 OK", &description(service, "ctl?a=1&amp;b=2"));
        }
        assert!(request.starts_with("POST /desc/ctl?a=1&b=2 HTTP/1.1\r\n"), "{request}");
        let action = header(request, "soapaction").unwrap().trim_matches('"');
        let action = action.strip_prefix(service).unwrap().strip_prefix('#').unwrap();
        let mut port = 0;
        match action {
            "GetExternalIPAddress" => {
                // In pieces, as many small servers send it.
                let body = format!("<a><b:NewExternalIPAddress>{ip}</b:NewExternalIPAddress></a>");
                let (first, second) = body.split_at(20);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:X};x=y\r\n{second}\r\n0\r\n\r\n",
                    first.len(),
                    second.len()
                );
            }
            "AddPortMapping" => {
                port = argument(request, "NewExternalPort").parse().unwrap();
                assert_eq!(argument(request, "NewProtocol"), "UDP");
                assert_eq!(argument(request, "NewInternalPort"), "25599");
                assert_eq!(argument(request, "NewInternalClient"), "127.0.0.1");
                match add(port, argument(request, "NewLeaseDuration").parse().unwrap()) {
                    0 => respond(stream, "200 OK", "<ok/>"),
                    code => fault(stream, code),
                }
            }
            "DeletePortMapping" => {
                port = argument(request, "NewExternalPort").parse().unwrap();
                respond(stream, "200 OK", "<ok/>");
            }
            other => panic!("unknown action {other}"),
        }
        log.lock().unwrap().push((action.into(), port));
    });
    router.ssdp(format!("http://{address}/desc/root.xml"))
}

#[test]
fn nat_pmp_maps_renews_and_removes() {
    let log = Log::default();
    let mut router = Router::default();
    let pmp = pmp_router(&mut router, PUBLIC, 40_000, log.clone());
    let mapping = Mapping::start_with(25_599, move || net(Some(pmp), None));
    wait_for("mapping", || mapping.external().is_some());
    assert!(!mapping.searching());
    assert_eq!(mapping.external(), Some(SocketAddr::from((PUBLIC, 40_000))));
    wait_for("renewal", || log.lock().unwrap().len() >= 3);
    drop(mapping);
    wait_for("removal", || {
        log.lock().unwrap().last() == Some(&(25_599, 0, 0))
    });
    let log = log.lock().unwrap();
    assert_eq!(log[0], (25_599, 25_599, LEASE));
    // Renewed as it was granted, not as it was first wanted.
    assert_eq!(log[1], (25_599, 40_000, LEASE));
}

#[test]
fn nat_pmp_ignores_answers_to_something_else() {
    let mut router = Router::default();
    let other_port = router.udp(|_| Some(vec![0, 129, 0, 0, 0, 0, 0, 1, 0, 9, 1, 1, 0, 0, 1, 1]));
    assert!(pmp_map(other_port, 25_599, 25_599, LEASE, SHORT).is_none());
    for answer in [
        vec![],
        vec![0],
        vec![0, 128, 0, 0],
        vec![2, 128, 0, 1],
        vec![0xFF; 60],
        vec![0, 128, 0, 3],
    ] {
        let address = router.udp(move |_| Some(answer.clone()));
        assert!(pmp_external(address, SHORT).is_none());
    }
    let refused = router.udp(|_| Some(vec![0, 129, 0, 2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]));
    let start = Instant::now();
    assert!(pmp_map(refused, 25_599, 25_599, LEASE, &[Duration::from_secs(5)]).is_none());
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn upnp_maps_renews_and_removes() {
    for service in SERVICES {
        let log = Log::default();
        let mut router = Router::default();
        let ssdp = upnp_router(&mut router, PUBLIC, service, |_, _| 0, log.clone());
        // NAT-PMP is asked first and nobody answers.
        let silent = router.udp(|_| None);
        let mapping = Mapping::start_with(25_599, move || net(Some(silent), Some(ssdp)));
        wait_for("mapping", || mapping.external().is_some());
        assert_eq!(mapping.external(), Some(SocketAddr::from((PUBLIC, 25_599))));
        let adds = || {
            log.lock()
                .unwrap()
                .iter()
                .filter(|(action, _)| action == "AddPortMapping")
                .count()
        };
        wait_for("renewal", || adds() >= 2);
        drop(mapping);
        let deleted = ("DeletePortMapping".to_owned(), 25_599);
        wait_for("removal", || log.lock().unwrap().last() == Some(&deleted));
    }
}

#[test]
fn upnp_takes_another_port_and_a_permanent_lease() {
    let mut router = Router::default();
    let ssdp = upnp_router(
        &mut router,
        PUBLIC,
        IP1,
        |port, lease| match (port, lease) {
            (_, 1..) => 725,
            (25_599, _) => 718,
            _ => 0,
        },
        Log::default(),
    );
    let held = discover(&net(None, Some(ssdp)), 25_599, &|_| false)
        .ok()
        .unwrap();
    assert_eq!(*held.external.ip(), PUBLIC);
    assert!((20_000..60_000).contains(&held.external.port()) && held.external.port() != 25_599);
}

#[test]
fn a_router_that_refuses_gives_no_mapping() {
    let log = Log::default();
    let mut router = Router::default();
    let ssdp = upnp_router(&mut router, PUBLIC, IP1, |_, _| 606, log.clone());
    let found = discover(&net(None, Some(ssdp)), 25_599, &|_| false);
    assert_eq!(found.err(), Some(Trouble::Refused));
    // It writes down what it did after answering, so it is waited for.
    drop(router);
    assert_eq!(log.lock().unwrap().len(), 2);
}

#[test]
fn a_router_with_its_own_word_for_no_leases_still_opens() {
    // (what a lease gets, what the first port gets without one)
    for (lease_code, taken_code) in [(402, 0), (501, 501), (725, 718)] {
        let mut router = Router::default();
        let ssdp = upnp_router(
            &mut router,
            PUBLIC,
            IP1,
            move |port, lease| match (port, lease) {
                (_, 1..) => lease_code,
                (25_599, _) => taken_code,
                _ => 0,
            },
            Log::default(),
        );
        let held = discover(&net(None, Some(ssdp)), 25_599, &|_| false)
            .ok()
            .unwrap();
        assert_eq!(held.external.port() == 25_599, taken_code == 0);
    }
}

#[test]
fn a_private_outside_address_opens_nothing() {
    let (pmp_log, upnp_log) = (Log::default(), Log::default());
    let mut router = Router::default();
    let pmp = pmp_router(
        &mut router,
        Ipv4Addr::new(100, 64, 3, 4),
        40_000,
        pmp_log.clone(),
    );
    let ssdp = upnp_router(
        &mut router,
        Ipv4Addr::new(192, 168, 1, 2),
        IP1,
        |_, _| 0,
        upnp_log.clone(),
    );
    let found = discover(&net(Some(pmp), Some(ssdp)), 25_599, &|_| false);
    assert_eq!(found.err(), Some(Trouble::Private));
    // It writes down what it did after answering, so it is waited for.
    drop(router);
    assert!(pmp_log.lock().unwrap().is_empty());
    assert_eq!(
        *upnp_log.lock().unwrap(),
        [("GetExternalIPAddress".to_owned(), 0)]
    );
}

#[test]
fn a_mapping_the_router_stops_renewing_is_gone() {
    let mut router = Router::default();
    let asked = AtomicBool::new(false);
    let pmp = router.udp(move |request| match request {
        [0, 0] => Some([&[0, 128, 0, 0, 0, 0, 0, 1][..], &PUBLIC.octets()].concat()),
        _ if !asked.swap(true, Ordering::Relaxed) => Some(
            [
                &[0, 129, 0, 0, 0, 0, 0, 1][..],
                &request[4..6],
                &[9, 9, 0, 0, 0, 60],
            ]
            .concat(),
        ),
        _ => Some(vec![0, 129, 0, 2]),
    });
    let mapping = Mapping::start_with(25_599, move || net(Some(pmp), None));
    wait_for("mapping", || mapping.external().is_some());
    wait_for("loss", || mapping.external().is_none());
}

#[test]
fn starting_and_dropping_never_wait_for_the_router() {
    let mut router = Router::default();
    let silent = router.udp(|_| None);
    let start = Instant::now();
    let mapping = Mapping::start_with(25_599, move || net(Some(silent), Some(silent)));
    assert!(mapping.external().is_none());
    drop(mapping);
    assert!(start.elapsed() < Duration::from_millis(250));

    // One that grants the mapping and then falls silent.
    let pmp = router.udp(|request| match request {
        [0, 0] => Some([&[0, 128, 0, 0, 0, 0, 0, 1][..], &PUBLIC.octets()].concat()),
        [.., 0, 0, 0, 0] => None,
        _ => Some([&[0, 129, 0, 0, 0, 0, 0, 1][..], &request[4..12]].concat()),
    });
    let mapping = Mapping::start_with(25_599, move || Net {
        pmp_waits: const { &[Duration::from_secs(3)] },
        ..net(Some(pmp), None)
    });
    wait_for("mapping", || mapping.external().is_some());
    let start = Instant::now();
    drop(mapping);
    assert!(start.elapsed() < DROP_WAIT + Duration::from_millis(250));
}

#[test]
fn a_search_believes_nobody_who_speaks_for_another() {
    let mut router = Router::default();
    for location in [
        "http://127.0.0.2:80/x",
        "http://192.168.1.1/x",
        "https://127.0.0.1/x",
        "http://localhost/x",
    ] {
        let ssdp = router.ssdp(location.into());
        assert!(
            search(&net(None, Some(ssdp)), &|_| false).is_empty(),
            "{location}"
        );
    }
    let ssdp = router.ssdp("http://127.0.0.1:81/x".into());
    assert_eq!(search(&net(None, Some(ssdp)), &|_| false).len(), 1);
    // The real rule does not trust loopback, nor anything public.
    let strict = Net {
        trusted: Net::current().trusted,
        ..net(None, Some(ssdp))
    };
    assert!(search(&strict, &|_| false).is_empty());
    assert!((strict.trusted)(Ipv4Addr::new(192, 168, 0, 1)) && !(strict.trusted)(PUBLIC));
}

#[test]
fn http_is_bounded_and_follows_nothing() {
    let mut router = Router::default();
    let ask = |address, time| http(address, b"GET / HTTP/1.1\r\n\r\n", time);
    let long = Duration::from_secs(5);

    let elsewhere = router.tcp(|_, _| panic!("a redirect was followed"));
    let redirect = router.tcp(move |_, stream| {
        let _ = write!(
            stream,
            "HTTP/1.1 302 Found\r\nLocation: http://{elsewhere}/\r\nContent-Length: 0\r\n\r\n"
        );
    });
    assert!(matches!(ask(redirect, long), Some((302, _))));
    assert!(
        describe(&Url {
            address: redirect,
            path: "/".into()
        })
        .is_empty()
    );

    let endless = router.tcp(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
        while stream.write_all(&[b'a'; 4096]).is_ok() {}
    });
    assert!(ask(endless, long).is_none());
    let endless_head = router.tcp(|_, stream| while stream.write_all(&[b'a'; 4096]).is_ok() {});
    assert!(ask(endless_head, long).is_none());
    let boastful = router.tcp(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\n");
    });
    assert!(ask(boastful, long).is_none());
    let short = router.tcp(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc");
    });
    assert!(ask(short, long).is_none());

    let dripping = router.tcp(|_, stream| {
        while stream.write_all(b"a").is_ok() {
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let start = Instant::now();
    assert!(ask(dripping, Duration::from_millis(300)).is_none());
    assert!(start.elapsed() < Duration::from_secs(1));

    let until_close = router.tcp(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.0 200 OK\r\n\r\nabc");
    });
    assert!(matches!(ask(until_close, long), Some((200, body)) if body == b"abc"));
}

#[test]
fn chunks_must_be_whole() {
    assert_eq!(
        unchunk(b"3\r\nabc\r\n0\r\n\r\n").as_deref(),
        Some(&b"abc"[..])
    );
    for bad in [
        &b""[..],
        b"3\r\nab",
        b"3\r\nabcd\r\n0\r\n\r\n",
        b"ffffffffffffffff\r\na",
        b"-1\r\n",
        b"3\r\nabc\r\n",
    ] {
        assert!(unchunk(bad).is_none());
    }
}

#[test]
fn control_addresses_stay_on_the_host() {
    let location = Url::parse("http://192.168.1.1:5000/a/root.xml?x=/y").unwrap();
    let joined = |reference: &str| {
        location
            .join(reference)
            .map(|url| format!("{}{}", url.address, url.path))
    };
    assert_eq!(joined("/ctl").as_deref(), Some("192.168.1.1:5000/ctl"));
    assert_eq!(joined("ctl").as_deref(), Some("192.168.1.1:5000/a/ctl"));
    assert_eq!(
        joined("http://192.168.1.1:81/ctl").as_deref(),
        Some("192.168.1.1:81/ctl")
    );
    for bad in [
        "http://192.168.1.2/ctl",
        "http://evil.example/",
        "http://192.168.1.1@8.8.8.8/",
        "/a\r\nX: y",
        "/a b",
    ] {
        assert!(joined(bad).is_none(), "{bad}");
    }
    assert!(joined(&"a".repeat(MAX_URL)).is_none());
    for bad in [
        "",
        "http://",
        "ftp://1.2.3.4/",
        "http://1.2.3.4:0/",
        "http://1.2.3.4:99999/",
        "http://[::1]/",
        "héééé://",
    ] {
        assert!(Url::parse(bad).is_none(), "{bad}");
    }

    let with_base = |base: &str| {
        let text = format!("<URLBase>{base}</URLBase>{}", description(IP1, "/ctl"));
        services_in(&location, &text)
            .into_iter()
            .map(|(url, _)| url.address.port())
            .collect::<Vec<_>>()
    };
    assert_eq!(with_base("http://192.168.1.1:82"), [82]);
    // A base on another host is not believed.
    assert_eq!(with_base("http://192.168.1.9:82"), [5000]);
    assert!(services_in(&location, &description(IP1, "http://10.0.0.1/ctl")).is_empty());
    assert_eq!(
        services_in(&location, &description(IP1, "/ctl").repeat(50)).len(),
        MAX_SERVICES
    );
}

#[test]
fn xml_survives_nonsense() {
    for text in [
        "",
        "<",
        "<a",
        "</",
        "<>",
        "</>",
        "<!--",
        "<a><",
        "<:>",
        "</a></b>",
        "<a>é</é>",
        "&<&>&",
    ] {
        elements(text);
    }
    assert_eq!(
        elements("<x:a b=\"c\"> 1 &amp;lt; </x:a><d/>"),
        [("a", "1 &lt;".to_owned()), ("d", String::new())]
    );
    let odd = "<a>\"'&</b>";
    assert!(!escape(odd).contains(['<', '>', '"', '\'']));
    assert_eq!(unescape(&escape(odd)), odd);
}

#[test]
fn the_default_gateway_is_the_cheapest_one() {
    let word = |ip: [u8; 4]| format!("{:08X}", u32::from_ne_bytes(ip));
    let table = format!(
        "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n\
         tun0\t00000000\t{}\t0003\t0\t0\t900\t00000000\t0\t0\t0\n\
         eth0\t00000000\t{}\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
         ppp0\t00000000\t00000000\t0001\t0\t0\t0\t00000000\t0\t0\t0\n\
         eth0\t{}\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\nbroken\n",
        word([10, 0, 0, 1]),
        word([192, 168, 1, 254]),
        word([192, 168, 1, 0]),
    );
    assert_eq!(gateway_in(&table), Some(Ipv4Addr::new(192, 168, 1, 254)));
    assert_eq!(gateway_in(""), None);
}

#[test]
fn only_public_addresses_count_as_outside() {
    for ip in [
        "10.1.1.1",
        "172.20.0.1",
        "192.168.0.1",
        "100.64.0.1",
        "100.127.255.255",
        "0.0.0.0",
        "127.0.0.1",
    ] {
        assert!(!is_public(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "169.254.1.1",
        "192.0.0.2",
        "198.19.0.1",
        "224.0.0.1",
        "255.255.255.255",
    ] {
        assert!(!is_public(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["100.63.0.1", "100.128.0.1", "198.20.0.1", "8.8.8.8"] {
        assert!(is_public(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn own_addresses_are_usable() {
    // There may be none on a machine without a network.
    for ip in lan_addresses() {
        assert!(!ip.is_loopback() && !ip.is_unspecified());
    }
}

fn found_at(location: String) -> Option<Vec<u8>> {
    Some(format!("HTTP/1.1 200 OK\r\nLocation: {location}\r\n\r\n").into())
}

// Only Linux has all of 127.0.0.0/8 without being told.
#[cfg(target_os = "linux")]
#[test]
fn a_loud_neighbour_does_not_hide_the_router() {
    let mut router = Router::default();
    let asked = AtomicUsize::new(0);
    let neighbour = router.udp_on(Ipv4Addr::new(127, 0, 0, 2), move |_| {
        let at = asked.fetch_add(1, Ordering::Relaxed);
        found_at(format!("http://127.0.0.2/{at}"))
    });
    // The router takes its time, as the search's MX allows.
    let ssdp = router.udp(|_| {
        std::thread::sleep(Duration::from_millis(500));
        found_at("http://127.0.0.1/desc".into())
    });
    let net = Net {
        ssdp: vec![neighbour, neighbour, neighbour, ssdp],
        ssdp_waits: const { &[Duration::from_millis(1200)] },
        ..net(Some(ssdp), None)
    };
    let found = search(&net, &|_| false);
    assert_eq!(found.len(), MAX_DEVICES);
    assert_eq!(found[0].host(), Ipv4Addr::LOCALHOST);
}

#[test]
fn being_told_to_stop_is_heeded_between_devices() {
    let mut router = Router::default();
    let described = Arc::new(AtomicUsize::new(0));
    let count = described.clone();
    let http = router.tcp(move |_, stream| {
        count.fetch_add(1, Ordering::Relaxed);
        respond(stream, "404 Not Found", "");
    });
    let asked = AtomicUsize::new(0);
    let ssdp = router.udp(move |_| {
        let at = asked.fetch_add(1, Ordering::Relaxed);
        found_at(format!("http://{http}/{at}"))
    });
    let stop = |_| described.load(Ordering::Relaxed) > 0;
    assert!(discover(&net(None, Some(ssdp)), 25_599, &stop).is_err());
    assert_eq!(described.load(Ordering::Relaxed), 1);
}

#[test]
fn nothing_is_opened_after_being_told_to_stop() {
    let mut router = Router::default();
    let stop = Arc::new(AtomicBool::new(false));
    let mapped = Arc::new(AtomicBool::new(false));
    let (stopping, mapping) = (stop.clone(), mapped.clone());
    let pmp = router.udp(move |request| match request {
        [0, 0] => {
            stopping.store(true, Ordering::Relaxed);
            Some([&[0, 128, 0, 0, 0, 0, 0, 1][..], &PUBLIC.octets()].concat())
        }
        _ => {
            mapping.store(true, Ordering::Relaxed);
            Some([&[0, 129, 0, 0, 0, 0, 0, 1][..], &request[4..12]].concat())
        }
    });
    let give_up = |_| stop.load(Ordering::Relaxed);
    assert!(discover(&net(Some(pmp), None), 25_599, &give_up).is_err());
    drop(router);
    assert!(!mapped.load(Ordering::Relaxed));
}

#[test]
fn a_mapping_whose_answer_is_lost_is_taken_back() {
    let mut router = Router::default();
    let log: Log<u32> = Log::default();
    let theirs = log.clone();
    let pmp = router.udp(move |request| match request {
        [0, 0] => Some([&[0, 128, 0, 0, 0, 0, 0, 1][..], &PUBLIC.octets()].concat()),
        [.., a, b, c, d] => {
            let lease = u32::from_be_bytes([*a, *b, *c, *d]);
            theirs.lock().unwrap().push(lease);
            None
        }
        _ => None,
    });
    assert!(discover(&net(Some(pmp), None), 25_599, &|_| false).is_err());
    drop(router);
    assert_eq!(log.lock().unwrap().last(), Some(&0));

    let log: Log<String> = Log::default();
    let mut router = Router::default();
    let ssdp = sulky_router(&mut router, log.clone(), "127.0.0.1", |_, _| {});
    assert!(discover(&net(None, Some(ssdp)), 25_599, &|_| false).is_err());
    drop(router);
    assert_eq!(
        *log.lock().unwrap(),
        [
            "GetExternalIPAddress",
            "AddPortMapping",
            "GetSpecificPortMappingEntry",
            "DeletePortMapping"
        ]
    );
}

/// A UPnP router whose AddPortMapping is answered by `add`, given how many came before, and which
/// says `client` has every port.
fn sulky_router(
    router: &mut Router,
    log: Log<String>,
    client: &'static str,
    add: impl Fn(usize, &mut TcpStream) + Send + 'static,
) -> SocketAddrV4 {
    let http = router.tcp(move |request, stream| {
        if request.starts_with("GET ") {
            return respond(stream, "200 OK", &description(IP1, "/ctl"));
        }
        let action = header(request, "soapaction").unwrap().trim_matches('"');
        let action = action.rsplit_once('#').unwrap().1.to_owned();
        let before = {
            let mut log = log.lock().unwrap();
            log.push(action.clone());
            log.iter().filter(|known| **known == action).count() - 1
        };
        match action.as_str() {
            "GetExternalIPAddress" => respond(
                stream,
                "200 OK",
                &format!("<NewExternalIPAddress>{PUBLIC}</NewExternalIPAddress>"),
            ),
            "AddPortMapping" => add(before, stream),
            "GetSpecificPortMappingEntry" => respond(
                stream,
                "200 OK",
                &format!(
                    "<NewInternalPort>25599</NewInternalPort>\
                     <NewInternalClient>{client}</NewInternalClient>"
                ),
            ),
            _ => respond(stream, "200 OK", ""),
        }
    });
    router.ssdp(format!("http://{http}/desc"))
}

#[test]
fn a_port_somebody_else_has_taken_since_is_left_to_them() {
    for (client, ours) in [("127.0.0.9", false), ("127.0.0.1", true)] {
        let log: Log<String> = Log::default();
        let mut router = Router::default();
        // Granted once; from then on the port is in use.
        let ssdp = sulky_router(&mut router, log.clone(), client, |before, stream| {
            if before == 0 {
                respond(stream, "200 OK", "");
            } else {
                fault(stream, 718);
            }
        });
        let mapping = Mapping::start_with(25_599, move || Net {
            retry: Duration::from_secs(60),
            ..net(None, Some(ssdp))
        });
        wait_for("mapping", || mapping.external().is_some());
        wait_for("loss", || mapping.external().is_none());
        drop(mapping);
        drop(router);
        let deleted = log
            .lock()
            .unwrap()
            .iter()
            .any(|action| action == "DeletePortMapping");
        assert_eq!(deleted, ours, "{client}");
    }
}

#[test]
fn a_gateway_beside_the_way_out_is_not_asked() {
    // As with a VPN: the internet is reached from its address, the router from another.
    let vpn = Some(Ipv4Addr::new(10, 8, 0, 2));
    assert!(!on_the_way_out(Ipv4Addr::LOCALHOST, vpn));
    assert!(!on_the_way_out(Ipv4Addr::LOCALHOST, None));
    assert!(on_the_way_out(
        Ipv4Addr::LOCALHOST,
        Some(Ipv4Addr::LOCALHOST)
    ));
}

#[test]
fn dropping_while_the_port_is_being_opened_still_closes_it() {
    let mut router = Router::default();
    let log: Log<bool> = Log::default();
    let theirs = log.clone();
    let pmp = router.udp(move |request| match request {
        [0, 0] => Some([&[0, 128, 0, 0, 0, 0, 0, 1][..], &PUBLIC.octets()].concat()),
        _ => {
            let opens = !request.ends_with(&[0; 4]);
            theirs.lock().unwrap().push(opens);
            if opens {
                std::thread::sleep(Duration::from_millis(80));
            }
            Some([&[0, 129, 0, 0, 0, 0, 0, 1][..], &request[4..12]].concat())
        }
    });
    let mapping = Mapping::start_with(25_599, move || net(Some(pmp), None));
    wait_for("opening", || !log.lock().unwrap().is_empty());
    assert!(mapping.external().is_none());
    // The process may end right after this, and the thread with it.
    drop(mapping);
    assert_eq!(*log.lock().unwrap(), [true, false]);
}
