mod support;

use std::io::Read;
use std::net::TcpStream;

#[test]
fn sshd_accepts_tcp() {
    let Some(sshd) = support::sshd::TestSshd::start() else {
        return;
    };
    let mut s = TcpStream::connect(("127.0.0.1", sshd.port)).unwrap();
    let mut buf = [0u8; 8];
    s.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"SSH-2.0-");
}
