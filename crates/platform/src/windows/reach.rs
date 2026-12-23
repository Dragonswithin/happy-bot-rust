//! Ask another computer for an answer, as `ping` does. This blocks.
use std::{ffi::c_void, io, mem::size_of, net::IpAddr, ptr, time::Duration};
use windows::Win32::{
    Foundation::HANDLE,
    NetworkManagement::IpHelper::{
        ICMP_ECHO_REPLY, ICMPV6_ECHO_REPLY_LH, IP_SUCCESS, Icmp6CreateFile, Icmp6SendEcho2,
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
    },
    Networking::WinSock::{AF_INET6, IN6_ADDR, SOCKADDR_IN6},
};

const MESSAGE: [u8; 32] = *b"abcdefghijklmnopqrstuvwabcdefghi";

/// The connection for these messages, which has a way of its own to be closed.
struct Line(HANDLE);
impl Drop for Line {
    fn drop(&mut self) {
        // SAFETY: this value owns the open handle and closes it once.
        let _ = unsafe { IcmpCloseHandle(self.0) };
    }
}
/// Send one message. The value is the time until the answer, or nothing if there
/// was none within `wait`.
pub fn ping(address: IpAddr, wait: Duration) -> io::Result<Option<Duration>> {
    let wait = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX);
    // Enough for the answer, the message in it and an error report.
    let mut answer = [0u64; 64];
    let size = size_of::<[u64; 64]>() as u32;
    let message = MESSAGE.as_ptr().cast::<c_void>();
    let length = MESSAGE.len() as u16;
    let place = answer.as_mut_ptr().cast::<c_void>();
    // SAFETY: the buffers are as large as Windows is told and stay until it has
    // answered. The answer is aligned, and read only if there is one.
    let (status, time) = unsafe {
        match address {
            IpAddr::V4(to) => {
                let line = Line(IcmpCreateFile()?);
                let to = u32::from_ne_bytes(to.octets());
                if IcmpSendEcho(line.0, to, message, length, None, place, size, wait) == 0 {
                    return Ok(None);
                }
                let answer = ptr::read(place.cast::<ICMP_ECHO_REPLY>());
                (answer.Status, answer.RoundTripTime)
            }
            IpAddr::V6(to) => {
                let line = Line(Icmp6CreateFile()?);
                let mut from = SOCKADDR_IN6 {
                    sin6_family: AF_INET6,
                    ..Default::default()
                };
                let any = from;
                from.sin6_addr = IN6_ADDR::from(to);
                let to = from;
                let answers = Icmp6SendEcho2(
                    line.0, None, None, None, &any, &to, message, length, None, place, size, wait,
                );
                if answers == 0 {
                    return Ok(None);
                }
                let answer = ptr::read(place.cast::<ICMPV6_ECHO_REPLY_LH>());
                (answer.Status, answer.RoundTripTime)
            }
        }
    };
    Ok((status == IP_SUCCESS).then(|| Duration::from_millis(time.into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_answers_and_an_unused_address_does_not() {
        let ask = |address: &str, wait| ping(address.parse().unwrap(), wait).unwrap();
        for address in ["127.0.0.1", "::1"] {
            let time = ask(address, Duration::from_secs(2));
            println!("{address}: {time:?}");
            assert!(
                time.is_some_and(|t| t < Duration::from_secs(1)),
                "{address}"
            );
        }
        // Reserved for examples, so nobody has it.
        assert_eq!(ask("192.0.2.1", Duration::from_millis(300)), None);
    }
}
