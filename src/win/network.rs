//! Which of this PC's networks the dashboard may listen in, and the one firewall
//! rule it needs.
use crate::remote::{Access, Place};
use std::net::Ipv4Addr;
use windows::core::{w, Interface, BSTR, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, VARIANT_TRUE};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::Networking::NetworkListManager::*;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Variant::VARIANT;

/// The uninstaller looks for this name too.
pub const RULE: &str = "SiR Audio dashboard";

const ETHERNET: u32 = 6;
const WIFI: u32 = 71;

/// Looks at the networks and the firewall, changing nothing.
pub fn access() -> Access {
    super::devices::init_com();
    let found = networks();
    if found.is_empty() {
        return Access::NoNetwork;
    }
    let home: Vec<Place> = found.iter().filter(|n| n.1).map(|n| n.0).collect();
    if home.is_empty() {
        return Access::Public;
    }
    // Listening without a rule would make Windows ask in its own words, and
    // offer to open far more than is needed.
    if allowed().unwrap_or(false) { Access::Ready(home) } else { Access::Firewall }
}

/// Addresses on real network cards that lead to a router, and whether Windows
/// treats that network as private. Leaves out VPNs and virtual machines.
fn networks() -> Vec<(Place, bool)> {
    let private = private_adapters().unwrap_or_default();
    let mut out = Vec::new();
    unsafe {
        let mut size = 32 * 1024;
        let mut buf: Vec<u64> = Vec::new();
        for _ in 0..3 {
            buf = vec![0; size as usize / 8 + 1];
            match GetAdaptersAddresses(AF_INET.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS, None, Some(buf.as_mut_ptr().cast()), &mut size) {
                0 => break,
                111 => buf.clear(), // too small; now it is known how large
                _ => return out,
            }
        }
        if buf.is_empty() {
            return out;
        }
        let mut next = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while let Some(a) = next.as_ref() {
            next = a.Next;
            if a.OperStatus != IfOperStatusUp || ![ETHERNET, WIFI].contains(&a.IfType) || a.FirstGatewayAddress.is_null() {
                continue;
            }
            let id = a.AdapterName.to_string().unwrap_or_default().to_uppercase();
            let mut one = a.FirstUnicastAddress;
            while let Some(u) = one.as_ref() {
                one = u.Next;
                let Some(s) = (u.Address.lpSockaddr as *const SOCKADDR_IN).as_ref() else { continue };
                if s.sin_family != AF_INET {
                    continue;
                }
                let ip = Ipv4Addr::from(u32::from_be(s.sin_addr.S_un.S_addr));
                if ip.is_private() {
                    out.push((Place { ip, prefix: u.OnLinkPrefixLength }, private.contains(&id)));
                }
            }
        }
    }
    out
}

/// Ids of the network cards whose network Windows treats as private.
fn private_adapters() -> windows::core::Result<Vec<String>> {
    let mut out = Vec::new();
    unsafe {
        let list: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
        let all = list.GetNetworkConnections()?;
        loop {
            let mut one = [None];
            let mut n = 0;
            if all.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(c) = one[0].take() else { break };
            if c.GetNetwork().and_then(|n| n.GetCategory()) == Ok(NLM_NETWORK_CATEGORY_PRIVATE) {
                out.push(braces(&c.GetAdapterId()?));
            }
        }
    }
    Ok(out)
}

fn braces(g: &GUID) -> String {
    format!("{{{g:?}}}").to_uppercase()
}

fn this_program() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

/// Whether phones get through Windows Firewall to this program.
fn allowed() -> windows::core::Result<bool> {
    unsafe {
        let policy: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_ALL)?;
        // Turned off, or another firewall is in charge.
        if policy.get_FirewallEnabled(NET_FW_PROFILE2_PRIVATE)? != VARIANT_TRUE {
            return Ok(true);
        }
        let rules = policy.Rules()?;
        let Ok(first) = rules.Item(&BSTR::from(RULE)) else { return Ok(false) };
        if good(&first) {
            return Ok(true);
        }
        // The app was moved: another rule of the same name may be the right one.
        let all: IEnumVARIANT = rules._NewEnum()?.cast()?;
        loop {
            let mut one = [VARIANT::default()];
            let mut n = 0;
            if all.Next(&mut one, &mut n).is_err() || n == 0 {
                return Ok(false);
            }
            let v = &one[0].Anonymous.Anonymous.Anonymous.pdispVal;
            if v.as_ref().and_then(|d| d.cast::<INetFwRule>().ok()).is_some_and(|r| good(&r)) {
                return Ok(true);
            }
        }
    }
}

unsafe fn good(r: &INetFwRule) -> bool {
    r.Name().is_ok_and(|n| n == RULE)
        && r.Enabled().is_ok_and(|e| e == VARIANT_TRUE)
        && r.Action().is_ok_and(|a| a == NET_FW_ACTION_ALLOW)
        && r.Profiles().is_ok_and(|p| p & NET_FW_PROFILE2_PRIVATE.0 != 0)
        && r.ApplicationName().is_ok_and(|a| String::from_utf16_lossy(&a).eq_ignore_ascii_case(&this_program()))
}

/// Only this program, only private networks, only devices in the same network.
fn rule(program: &str) -> String {
    format!("advfirewall firewall add rule name=\"{RULE}\" dir=in action=allow enable=yes profile=private remoteip=localsubnet protocol=TCP program=\"{program}\" description=\"Lets phones and tablets you paired reach SiR Audio.\"")
}

/// Asks Windows, which asks the user, to add the rule. Waits for the answer.
pub fn ask_for_rule() -> bool {
    let ok = netsh(&rule(&this_program()));
    note!("Dashboard: firewall rule {}", if ok { "added" } else { "not added" });
    ok
}

/// For the uninstaller. Only bothers the user if there is something to remove.
pub fn remove_rule() {
    super::devices::init_com();
    let there = || -> windows::core::Result<bool> {
        unsafe {
            let policy: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_ALL)?;
            Ok(policy.Rules()?.Item(&BSTR::from(RULE)).is_ok())
        }
    };
    if there().unwrap_or(false) {
        netsh(&format!("advfirewall firewall delete rule name=\"{RULE}\""));
    }
}

/// Runs Windows' own tool for firewall rules, with the user's permission.
fn netsh(args: &str) -> bool {
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let folder = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into());
    let netsh = HSTRING::from(format!(r"{folder}\System32\netsh.exe"));
    let args = HSTRING::from(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(netsh.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: 0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_err() {
            return false;
        }
        WaitForSingleObject(info.hProcess, 30_000);
        let mut code = 1;
        let ok = GetExitCodeProcess(info.hProcess, &mut code).is_ok() && code == 0;
        let _ = CloseHandle(info.hProcess);
        ok
    }
}

/// Windows' own page for the network, where it can be made private.
pub fn open_network_settings() {
    let _ = std::process::Command::new("explorer.exe").arg("ms-settings:network-status").spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads only. Whatever this PC has, nothing outside home networks turns up.
    #[test]
    fn only_home_networks_are_offered() {
        crate::win::devices::init_com();
        for (p, private) in networks() {
            println!("prefix /{}, private network: {private}", p.prefix);
            assert!(p.ip.is_private() && p.prefix >= 8);
        }
        println!("private cards: {}, rule there: {:?}", private_adapters().unwrap().len(), allowed());
    }

    #[test]
    fn the_rule_is_as_narrow_as_it_can_be() {
        let r = rule(r"C:\Program Files\SiR Audio\sir-audio.exe");
        for part in ["dir=in", "profile=private", "remoteip=localsubnet", "protocol=TCP", r#"program="C:\Program Files\SiR Audio\sir-audio.exe""#] {
            assert!(r.contains(part), "{part}");
        }
    }
}
