//! The U1's camera with its waits made short, against a stand-in on
//! 127.0.0.1.

use super::*;
use crate::hosts::{
    Connection, Timeouts,
    mock::{Camera, Printer, U1Setup, U1State, u1},
};

fn quick() -> Times {
    Times {
        unseen: Duration::from_millis(400),
        renew: Duration::from_secs(60),
        retry: Duration::from_millis(100),
        patience: Duration::from_millis(300),
        still: Duration::from_millis(300),
    }
}

struct Stand {
    http: Http,
    monitors: Arc<Monitors>,
    state: Arc<Mutex<U1State>>,
    _printer: Printer,
}

fn stand(camera: Camera, times: Times) -> Stand {
    let (printer, state) = u1(U1Setup {
        camera,
        ..U1Setup::default()
    });
    let connection = Connection {
        print_host: printer.address(),
        ..Connection::default()
    };
    Stand {
        http: Http::new(&connection, Timeouts::default()).unwrap(),
        monitors: Arc::new(Monitors::with(times)),
        state,
        _printer: printer,
    }
}

impl Stand {
    fn calls(&self, method: &str) -> usize {
        let state = lock(&self.state);
        state.camera_calls.iter().filter(|c| c.0 == method).count()
    }

    /// Asks for pictures until `done`, or what a picture failed with.
    fn watch(&self, mut done: impl FnMut(&Self) -> bool) -> Option<String> {
        let until = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < until, "waited too long");
            if let Err(why) = self.monitors.frame(&self.http) {
                return Some(why);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

const START: &str = "camera.start_monitor";
const STOP: &str = "camera.stop_monitor";

#[test]
fn a_camera_nobody_looks_at_is_stopped_whatever_became_of_the_page() {
    let stand = stand(Camera::Live, quick());
    stand.monitors.start(&stand.http).unwrap();
    // Looked at for longer than it may go unseen: it goes on.
    let since = Instant::now();
    let lost = stand.watch(|_| since.elapsed() > Duration::from_millis(900));
    assert_eq!((lost, stand.calls(STOP)), (None, 0));
    // Then no more: it is stopped once.
    let until = Instant::now() + Duration::from_secs(10);
    while stand.calls(STOP) == 0 {
        assert!(Instant::now() < until, "never stopped");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!lock(&stand.state).monitor);
    assert!(stand.monitors.frame(&stand.http).is_err());
    assert_eq!((stand.calls(START), stand.calls(STOP)), (1, 1));
}

#[test]
fn a_camera_looked_at_is_asked_for_again_before_the_printer_ends_it() {
    let stand = stand(
        Camera::Live,
        Times {
            renew: Duration::from_millis(200),
            ..quick()
        },
    );
    stand.monitors.start(&stand.http).unwrap();
    assert_eq!(stand.watch(|stand| stand.calls(START) >= 3), None);
    stand.monitors.stop(&stand.http).unwrap();
    assert!(!lock(&stand.state).monitor);
}

#[test]
fn a_camera_without_a_live_picture_is_stopped_and_says_so() {
    for (camera, why) in [
        (
            Camera::Missing,
            "The printer's camera sent no picture (HTTP 404).",
        ),
        (Camera::NoPicture, "The printer's camera sent no picture."),
        (Camera::Still, "The printer's camera sends no new picture."),
    ] {
        let stand = stand(camera, quick());
        stand.monitors.start(&stand.http).unwrap();
        assert_eq!(stand.watch(|_| false).as_deref(), Some(why), "{camera:?}");
        assert_eq!(stand.calls(STOP), 1, "{camera:?}");
        // "Try again" starts it anew.
        stand.monitors.start(&stand.http).unwrap();
        assert_eq!(stand.calls(START), 2);
    }
}

#[test]
fn only_a_picture_on_the_printer_itself_is_fetched() {
    assert_eq!(
        picture_path("/files/camera/monitor.jpg").unwrap(),
        "server/files/camera/monitor.jpg"
    );
    for url in [
        "",
        "http://192.0.2.1/monitor.jpg",
        "/../secrets",
        "/files/a?b=c",
        "files/camera/monitor.jpg",
        "/files/camera/monitor.jpg.enc",
    ] {
        assert!(picture_path(url).is_err(), "{url}");
    }
}
