// Only built into the ephemeral test VM. Both UDP endpoints are loopback.
// The virtio port carries one ephemeral invitation and the QUIC datagrams.
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    net::UdpSocket,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn send(port: &mut File, data: &[u8]) {
    assert!(data.len() <= 4096);
    port.write_all(&(data.len() as u16).to_be_bytes()).unwrap();
    port.write_all(data).unwrap();
}
fn recv(port: &mut File) -> Vec<u8> {
    let mut size = [0; 2];
    port.read_exact(&mut size).unwrap();
    let len = u16::from_be_bytes(size) as usize;
    assert!(len <= 4096);
    let mut bytes = vec![0; len];
    port.read_exact(&mut bytes).unwrap();
    bytes
}
fn main() {
    let mut port = (0..100)
        .find_map(|_| {
            thread::sleep(Duration::from_millis(10));
            let path = std::fs::read_dir("/dev")
                .ok()?
                .flatten()
                .find(|f| f.file_name().to_string_lossy().starts_with("vport"))?;
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(path.path())
                .ok()?;
            Some(file)
        })
        .expect("Test console port unavailable");
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    send(&mut port, b"ready");
    let mode = recv(&mut port);
    let serving = mode == b"linux-host";
    let mut command = Command::new("stream");
    command
        .env("STREAM_RELIABLE", "1")
        .env("STREAM_SECONDS", "5")
        .env("STREAM_FPS", "30");
    let mut child = if serving {
        let mut server = command
            .args(["host", "demo", "127.0.0.1:4343"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(server.stdout.take().unwrap()).lines();
        assert!(lines.next().unwrap().unwrap().starts_with("Host "));
        send(&mut port, lines.next().unwrap().unwrap().as_bytes());
        udp.connect("127.0.0.1:4343").unwrap();
        // Keep the pipe open and discard any subsequent server status messages.
        thread::spawn(move || for _ in lines {});
        server
    } else {
        assert_eq!(mode, b"mac-host");
        let invitation = recv(&mut port);
        let mut client = command
            .args(["verify", &udp.local_addr().unwrap().to_string()])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = client.stdin.take().unwrap();
        input.write_all(&invitation).unwrap();
        input.write_all(b"\n").unwrap();
        drop(input);
        let mut buf = [0; 4096];
        // Busy hosts can delay a cold VM's first client process. Keep a bounded
        // deadline and distinguish an early client exit from a startup timeout.
        udp.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(25);
        let (n, source) = loop {
            match udp.recv_from(&mut buf) {
                Ok(packet) => break packet,
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    if let Some(status) = client.try_wait().unwrap() {
                        panic!("Verifier exited before sending a datagram: {status}");
                    }
                    assert!(
                        Instant::now() < deadline,
                        "Verifier did not start QUIC in 25 seconds"
                    );
                }
                Err(e) => panic!("Cannot receive initial datagram: {e}"),
            }
        };
        assert!(source.ip().is_loopback());
        udp.connect(source).unwrap();
        send(&mut port, &buf[..n]);
        client
    };
    let output = udp.try_clone().unwrap();
    let mut reader = port.try_clone().unwrap();
    thread::spawn(move || {
        loop {
            let bytes = recv(&mut reader);
            if bytes.is_empty() {
                break;
            }
            if output.send(&bytes).is_err() {
                break;
            }
        }
    });
    udp.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let mut buf = [0; 4096];
    loop {
        if let Ok(n) = udp.recv(&mut buf) {
            send(&mut port, &buf[..n]);
        }
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            send(&mut port, &[]);
            break;
        }
    }
    println!("STREAM_LINK_OK");
}
