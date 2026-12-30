//! Mock printers on 127.0.0.1 to measure `edge-hub` with: `mocks <count>`
//! starts as many Klipper printers, each with a webcam that sends pictures
//! of 60 KB fifteen times a second to whoever looks, and prints their
//! addresses. They go when its input ends.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::Duration,
};

use edge_devices::hosts::mock;

const PICTURE: usize = 60 * 1024;

fn play(mut stream: TcpStream) -> std::io::Result<()> {
    let mut asked = [0; 1024];
    let _ = stream.read(&mut asked)?;
    stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\n\r\n",
    )?;
    for number in 0u64.. {
        let mut picture = mock::jpeg(number);
        picture.resize(PICTURE - 2, 7);
        picture.extend([0xFF, 0xD9]);
        write!(
            stream,
            "--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
            picture.len()
        )?;
        stream.write_all(&picture)?;
        stream.write_all(b"\r\n")?;
        std::thread::sleep(Duration::from_millis(66));
    }
    Ok(())
}

fn main() {
    let count = std::env::args()
        .nth(1)
        .and_then(|count| count.parse().ok())
        .unwrap_or(1);
    let webcam = TcpListener::bind("127.0.0.1:0").expect("a port on 127.0.0.1");
    let port = webcam.local_addr().expect("its port").port();
    std::thread::spawn(move || {
        for stream in webcam.incoming().flatten() {
            std::thread::spawn(move || play(stream));
        }
    });
    let url: &'static str = format!("http://127.0.0.1:{port}/stream").leak();
    let printers: Vec<_> = (0..count)
        .map(|_| {
            mock::u1(mock::U1Setup {
                state: "printing",
                webcam: Some(("mjpegstreamer", url)),
                ..mock::U1Setup::default()
            })
        })
        .collect();
    for (printer, _) in &printers {
        println!("{}", printer.address());
    }
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}
