//! Helps when a firewall keeps the computers apart.

#[cfg(windows)]
pub use system::allow;
pub use system::help;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Help {
    /// [`allow`] can do it, after Windows has asked the user.
    #[cfg(windows)]
    Allow,
    /// The user has to run this in a terminal.
    Command(String),
}

#[cfg(target_os = "linux")]
mod system {
    use std::path::Path;

    use super::Help;

    /// Only for the firewalls that desktops usually come with.
    pub fn help(port: u16) -> Option<Help> {
        let is_there = |program: &str| {
            let folders = ["/usr/bin", "/usr/sbin", "/bin", "/sbin"];
            folders.iter().any(|f| Path::new(f).join(program).exists())
        };
        // Everyone may read this file, but not ask ufw itself.
        let settings = std::fs::read_to_string("/etc/ufw/ufw.conf").unwrap_or_default();
        let is_on = settings.lines().any(|line| line.trim() == "ENABLED=yes");
        if is_there("ufw") && is_on {
            return Some(Help::Command(format!("sudo ufw allow {port}/udp")));
        }
        is_there("firewall-cmd").then(|| {
            Help::Command(format!(
                "sudo firewall-cmd --permanent --add-port={port}/udp && sudo firewall-cmd --reload"
            ))
        })
    }
}

#[cfg(windows)]
mod system {
    use std::{
        os::windows::ffi::OsStrExt,
        ptr::{null, null_mut},
    };

    use anyhow::{Context, Result, ensure};
    use windows_sys::{
        Win32::{
            Foundation::CloseHandle,
            System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
            UI::{
                Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_HIDE,
            },
        },
        w,
    };

    use super::Help;
    use crate::{files, tr};

    pub fn help(_: u16) -> Option<Help> {
        Some(Help::Allow)
    }

    /// Allows this program in the firewall, for computers of the same network.
    /// Windows asks the user for permission. Blocks until it is done.
    pub fn allow() -> Result<()> {
        let program = std::env::current_exe()?;
        let shell = files::system().context("no system folder")?.join("cmd.exe");
        let rules = rules(&program.to_string_lossy());
        let wide = |text: &std::ffi::OsStr| text.encode_wide().chain([0]).collect::<Vec<_>>();
        let (shell, rules) = (wide(shell.as_os_str()), wide(rules.as_ref()));
        let mut order = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            hwnd: null_mut(),
            lpVerb: w!("runas"),
            lpFile: shell.as_ptr(),
            lpParameters: rules.as_ptr(),
            lpDirectory: null(),
            nShow: SW_HIDE,
            ..Default::default()
        };
        let mut code = 1;
        // SAFETY: all texts end with a zero and outlive the call. The process
        // is closed once, after its last use.
        unsafe {
            let started = ShellExecuteExW(&mut order) != 0 && !order.hProcess.is_null();
            ensure!(
                started,
                tr!("Windows hat das nicht erlaubt", "Windows did not allow it")
            );
            WaitForSingleObject(order.hProcess, INFINITE);
            GetExitCodeProcess(order.hProcess, &mut code);
            CloseHandle(order.hProcess);
        }
        ensure!(
            code == 0,
            tr!(
                "Die Firewall hat die Regel nicht angenommen",
                "The firewall did not take the rule"
            )
        );
        Ok(())
    }

    /// Whoever once answered no to Windows has a rule that blocks, and that
    /// one always wins. So the old ones go first.
    fn rules(program: &str) -> String {
        let netsh = "netsh advfirewall firewall";
        format!(
            "/d /c \"{netsh} delete rule name=all dir=in program=\"{program}\" & \
             {netsh} add rule name=\"Borderust\" dir=in action=allow protocol=UDP \
             remoteip=localsubnet program=\"{program}\"\""
        )
    }
}
