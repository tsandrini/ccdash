use super::*;

fn nic(name: &str, mac: &str, ipv4: &[&str], wake: bool) -> Nic {
    Nic {
        name: name.into(),
        mac: mac.into(),
        ipv4: ipv4.iter().map(|s| (*s).to_owned()).collect(),
        wake,
    }
}

fn report(nics: Vec<Nic>) -> MachineReport {
    MachineReport {
        at: 0,
        boot_at: 0,
        slept_ms: 0,
        resumed_at: None,
        os: None,
        kernel: String::new(),
        reboot_pending: None,
        cpu: Cpu {
            cores: 1,
            usage_pct: None,
            load: [0.0; 3],
            temp_c: None,
        },
        memory: Memory::default(),
        disks: Vec::new(),
        battery: None,
        nics,
        can_suspend: false,
        can_lock: false,
        locked: None,
    }
}

fn own() -> Vec<(String, Ipv4Addr, u8)> {
    vec![
        ("lo".into(), Ipv4Addr::LOCALHOST, 8),
        ("br0".into(), Ipv4Addr::new(10, 10, 0, 10), 24),
    ]
}

#[test]
fn a_magic_packet_is_six_ffs_and_the_mac_sixteen_times() {
    let mac = parse_mac("30:56:0f:74:65:de").unwrap();
    assert_eq!(mac, [0x30, 0x56, 0x0f, 0x74, 0x65, 0xde]);
    let p = magic_packet(mac);
    assert_eq!(&p[..6], &[0xff; 6]);
    for i in 0..16 {
        assert_eq!(&p[6 + i * 6..12 + i * 6], &mac);
    }
    assert_eq!(parse_mac("30-56-0F-74-65-DE"), Some(mac));
    assert_eq!(parse_mac("30:56:0f:74:65"), None);
    assert_eq!(parse_mac("30:56:0f:74:65:de:00"), None);
    assert_eq!(parse_mac("3:56:0f:74:65:de"), None);
}

#[test]
fn the_hub_wakes_through_a_network_it_shares() {
    let r = report(vec![
        nic("enp1", "aa:aa:aa:aa:aa:aa", &["192.168.31.5/24"], false),
        nic("enp17s0", "30:56:0f:74:65:de", &["10.10.0.204/24"], true),
    ]);
    assert_eq!(
        wake_path(Some(&r), &own(), None),
        Wake::Ready {
            mac: "30:56:0f:74:65:de".into(),
            to: "10.10.0.255:9".into()
        }
    );
    // NOTE: a shared network wins over `via`
    assert!(matches!(
        wake_path(Some(&r), &own(), Some("192.168.31.136")),
        Wake::Ready { ref to, .. } if to == "10.10.0.255:9"
    ));
}

#[test]
fn elsewhere_only_via_reaches_it() {
    let r = report(vec![nic(
        "enp131s0",
        "48:21:0b:7b:de:0d",
        &["192.168.31.136/24"],
        true,
    )]);
    let Wake::Unavailable { why } = wake_path(Some(&r), &own(), None) else {
        panic!("no shared network");
    };
    assert!(why.contains("192.168.31.0/24"), "{why}");
    assert_eq!(
        wake_path(Some(&r), &own(), Some("192.168.31.136")),
        Wake::Ready {
            mac: "48:21:0b:7b:de:0d".into(),
            to: "192.168.31.136:9".into()
        }
    );
    assert!(matches!(
        wake_path(Some(&r), &own(), Some("10.0.33.1:7")),
        Wake::Ready { ref to, .. } if to == "10.0.33.1:7"
    ));
    assert!(matches!(
        wake_path(Some(&r), &own(), Some("vila")),
        Wake::Unavailable { ref why } if why.contains("not an address")
    ));
}

#[test]
fn no_wake_card_no_report_no_wake() {
    let r = report(vec![nic(
        "enp0",
        "aa:bb:cc:dd:ee:ff",
        &["10.10.0.5/24"],
        false,
    )]);
    assert!(matches!(
        wake_path(Some(&r), &own(), Some("10.10.0.5")),
        Wake::Unavailable { ref why } if why.contains("wake-on-LAN on")
    ));
    assert!(matches!(
        wake_path(None, &own(), None),
        Wake::Unavailable { .. }
    ));
    let bare = report(vec![nic("enp0", "aa:bb:cc:dd:ee:ff", &[], true)]);
    assert!(matches!(
        wake_path(Some(&bare), &own(), None),
        Wake::Unavailable { ref why } if why.contains("no IPv4")
    ));
}

#[test]
fn addresses_lost_on_the_way_to_sleep_are_kept() {
    let old = report(vec![nic(
        "enp0",
        "aa:bb:cc:dd:ee:ff",
        &["10.10.0.5/24"],
        true,
    )]);
    let mut new = report(vec![nic("enp0", "aa:bb:cc:dd:ee:ff", &[], true)]);
    keep_addresses(&mut new, &old);
    assert_eq!(new.nics[0].ipv4, ["10.10.0.5/24"]);
}

#[test]
fn network_arithmetic() {
    assert_eq!(
        broadcast(Ipv4Addr::new(10, 10, 0, 204), 24),
        Ipv4Addr::new(10, 10, 0, 255)
    );
    assert_eq!(
        broadcast(Ipv4Addr::new(10, 0, 33, 16), 28),
        Ipv4Addr::new(10, 0, 33, 31)
    );
    assert_eq!(broadcast(Ipv4Addr::new(1, 2, 3, 4), 0), Ipv4Addr::BROADCAST);
    assert!(same_net(
        Ipv4Addr::new(10, 10, 0, 1),
        Ipv4Addr::new(10, 10, 0, 254),
        24
    ));
    assert!(!same_net(
        Ipv4Addr::new(10, 10, 0, 1),
        Ipv4Addr::new(10, 10, 1, 1),
        24
    ));
    assert_eq!(parse_net("10.10.0.204/33"), None);
}

#[cfg(unix)]
#[test]
fn proc_files_parse() {
    let stat = "cpu  100 5 50 1000 20 3 2 0 0 0\ncpu0 1 2 3 4 5 6 7 8\n";
    assert_eq!(cpu_ticks(stat), Some((160, 1180)));
    assert_eq!(cpu_ticks("intr 1 2 3"), None);
    assert_eq!(load("2.44 2.16 1.93 5/4600 2956962\n"), [2.44, 2.16, 1.93]);
    let mem = memory(concat!(
        "MemTotal:       65536000 kB\nMemFree:  1 kB\nMemAvailable:   49152000 kB\n",
        "SwapTotal:      8388604 kB\nSwapFree:       8388600 kB\n",
    ));
    assert_eq!(mem.total, 65_536_000 * 1024);
    assert_eq!(mem.used, 16_384_000 * 1024);
    assert_eq!(mem.swap_used, 4 * 1024);
    assert_eq!(
        os_name("NAME=NixOS\nPRETTY_NAME=\"NixOS 26.11 (Zokor)\"\n").as_deref(),
        Some("NixOS 26.11 (Zokor)")
    );
    assert_eq!(os_name("NAME=x\n"), None);
}

#[cfg(unix)]
#[test]
fn sysfs_reads_sensors_batteries_and_wired_cards() {
    let root = std::env::temp_dir().join(format!("ccdash-machine-{}", std::process::id()));
    let w = |p: &str, v: &str| {
        let path = root.join(p);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, v).unwrap();
    };
    w("class/hwmon/hwmon0/name", "nvme\n");
    w("class/hwmon/hwmon0/temp1_input", "43850\n");
    w("class/hwmon/hwmon1/name", "coretemp\n");
    w("class/hwmon/hwmon1/temp1_label", "Core 0\n");
    w("class/hwmon/hwmon1/temp1_input", "50000\n");
    w("class/hwmon/hwmon1/temp2_label", "Package id 0\n");
    w("class/hwmon/hwmon1/temp2_input", "61500\n");
    assert_eq!(cpu_temp(&root), Some(61.5));
    w("class/hwmon/hwmon2/name", "k10temp\n");
    w("class/hwmon/hwmon2/temp1_label", "Tctl\n");
    w("class/hwmon/hwmon2/temp1_input", "69750\n");
    assert_eq!(cpu_temp(&root), Some(69.75));

    assert_eq!(battery(&root), None);
    w("class/power_supply/hidpp_battery_0/type", "Battery\n");
    w("class/power_supply/hidpp_battery_0/scope", "Device\n");
    w("class/power_supply/hidpp_battery_0/capacity", "10\n");
    w("class/power_supply/AC/type", "Mains\n");
    w("class/power_supply/AC/online", "1\n");
    w("class/power_supply/BAT0/type", "Battery\n");
    w("class/power_supply/BAT0/capacity", "81\n");
    w("class/power_supply/BAT0/status", "Charging\n");
    assert_eq!(
        battery(&root),
        Some(Battery {
            pct: 81.0,
            status: "Charging".into(),
            ac: Some(true)
        })
    );

    w("class/net/enp17s0/type", "1\n");
    w("class/net/enp17s0/address", "30:56:0f:74:65:de\n");
    w("class/net/enp17s0/device/power/wakeup", "enabled\n");
    w("class/net/wlp16s0/type", "1\n");
    w("class/net/wlp16s0/address", "6e:79:bd:bf:91:9b\n");
    w("class/net/wlp16s0/device/power/wakeup", "disabled\n");
    w("class/net/wlp16s0/wireless/x", "");
    w("class/net/docker0/type", "1\n");
    w("class/net/docker0/address", "8a:13:97:bf:fa:51\n");
    w("class/net/tailscale0/type", "65534\n");
    let addrs = vec![
        ("enp17s0".to_owned(), Ipv4Addr::new(10, 10, 0, 204), 24),
        ("docker0".to_owned(), Ipv4Addr::new(172, 17, 0, 1), 16),
    ];
    assert_eq!(
        nics(&root, &addrs),
        vec![nic(
            "enp17s0",
            "30:56:0f:74:65:de",
            &["10.10.0.204/24"],
            true
        )]
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn this_machine_reads() {
    let mut s = Sampler::new(vec![root_disk(), root_disk()]).collector(true, false);
    let first = s.read();
    assert!(first.boot_at > 0 && first.boot_at <= first.at);
    assert!(first.cpu.cores >= 1);
    assert_eq!(first.cpu.usage_pct, None);
    assert_eq!(first.disks.len(), 1, "the same file system counts once");
    assert!(first.can_suspend);
    std::thread::sleep(Duration::from_millis(50));
    assert!(s.read().cpu.usage_pct.is_some());
    assert_eq!(s.woke(), None);
}

#[cfg(unix)]
#[test]
fn reboot_pending_compares_the_systems() {
    let run = std::env::temp_dir().join(format!("ccdash-run-{}", std::process::id()));
    assert_eq!(reboot_pending(&run), None);
    for sys in ["booted-system", "current-system"] {
        fs::create_dir_all(run.join(sys)).unwrap();
        for part in ["kernel", "initrd", "kernel-modules"] {
            let target = run.join(format!("{part}-1"));
            fs::write(&target, "").unwrap();
            std::os::unix::fs::symlink(&target, run.join(sys).join(part)).unwrap();
        }
    }
    assert_eq!(reboot_pending(&run), Some(false));
    let newer = run.join("kernel-2");
    fs::write(&newer, "").unwrap();
    fs::remove_file(run.join("current-system/kernel")).unwrap();
    std::os::unix::fs::symlink(&newer, run.join("current-system/kernel")).unwrap();
    assert_eq!(reboot_pending(&run), Some(true));
    fs::remove_dir_all(&run).unwrap();
}
