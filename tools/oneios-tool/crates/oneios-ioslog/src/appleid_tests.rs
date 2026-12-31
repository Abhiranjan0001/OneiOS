use super::*;

/// Lines as `ioslog show` writes them, by hand (no Apple file), in the shapes docs/userland.md records for the
/// S24 Ultra 24B156 sign-ins of 2026-12-04 and 2026-12-16.
const IOSLOG: &str = "\
2026-12-16 10:00:00.100000Z akd[169] Default [com.apple.authkit:anisette] Kicking off Anisette provisioning....
2026-12-16 10:00:00.200000Z akd[169] Error [com.apple.authkit:anisette] ADIGetIDMSRouting failed! Error: -45059
2026-12-16 10:00:00.300000Z adid[228] Error [com.apple.adid:core] Error A4: 4294922244
2026-12-16 10:00:01.000000Z akd[169] Default [com.apple.authkit:anisette] Start provisioning response code: 200
2026-12-16 10:00:01.100000Z akd[169] Default [com.apple.authkit:anisette] ADIProvisioningStart succeeded!
2026-12-16 10:00:02.000000Z akd[169] Error [com.apple.authkit:anisette] ADIProvisioningEnd failed. Error: -43004
2026-12-16 10:00:02.100000Z akd[169] Error [com.apple.authkit:anisette] Provisioning failed. No Anisette for you today! Error Domain=AKAnisetteError Code=-8004 \"(null)\" UserInfo={NSUnderlyingError=0x1 {Error Domain=AKUnderlyingADIErrors Code=-43004 \"(null)\"}}
2026-12-16 10:00:03.000000Z ctkd[90] Error [com.apple.ctk:acm] ACMContextCreate failed: -5
2026-12-16 10:00:04.000000Z akd[169] Error [com.apple.authkit:core] Authentication failed for user someone@example.com: Error Domain=AKAuthenticationError Code=-7018 \"(null)\" UserInfo={NSUnderlyingError=0x2 {Error Domain=AKAnisetteError Code=-8004 \"(null)\" UserInfo={NSUnderlyingError=0x3 {Error Domain=AKUnderlyingADIErrors Code=-43004 \"(null)\"}}}}
2026-12-16 10:00:05.000000Z akd[169] Default [com.apple.authkit:anisette] Start provisioning response code: 503
2026-12-16 10:00:06.000000Z SpringBoard[30] Default [com.apple.UIKit:EventDispatch] Error Domain=NSURLErrorDomain Code=-1004 \"not ours\"
";

/// xnuhost.log lines of a native iKernel session with the kernel's Apple ID lines.
const XNUHOST: &str = "\
[ 12218.493] xnuhost I thermal: the SoC rule: heavy from 95.0 C
[ 12280.578] xnuhost I ikernel: appleid: adid[228] IOKit lookup failed: no service: <dict><key>IOProviderClass</key><string>FairPlayIOKit</string></dict>
[ 12281.000] xnuhost I ikernel: appleid: fairplayd.H2[230] exit(0)
";

fn scan() -> Scan {
    let mut scan = Scan::new();
    crate::health::each_text_entry(IOSLOG.as_bytes(), |t, p, m, r| scan.add(Some(t), p, m, r)).unwrap();
    for line in XNUHOST.lines() {
        scan.add(None, "kernel", line, line);
    }
    scan
}

fn step<'a>(json: &'a Value, name: &str) -> &'a Value {
    json["steps"].as_array().unwrap().iter().find(|s| s["step"] == name).unwrap()
}

#[test]
fn the_first_step_that_only_failed_is_where_sign_in_stopped() {
    let json = scan().json(&["test".to_string()]);
    assert_eq!(json["schema"], "oneios-appleid/1");
    // FairPlay found no service (the kernel's line) before Anisette's end failed.
    assert_eq!(json["stopped"]["step"], "fairplay");
    assert_eq!(json["stopped"]["whose"], "ours");
    assert_eq!(step(&json, "anisette-start")["state"], "failed, also ok");
    assert_eq!(step(&json, "anisette-end")["state"], "failed");
    assert_eq!(step(&json, "anisette-end")["failed"], 2);
    assert_eq!(step(&json, "keychain")["state"], "failed");
    assert_eq!(step(&json, "sign-in")["state"], "failed");
    assert_eq!(step(&json, "adid")["state"], "not seen");
    // the network step counts only the account daemons' NSURL errors
    assert_eq!(step(&json, "network")["state"], "not seen");
}

#[test]
fn errors_keep_their_whole_chain_and_meaning() {
    let json = scan().json(&["test".to_string()]);
    let errors = json["errors"].as_array().unwrap();
    let key = |k: &str| errors.iter().find(|e| e["key"] == k).unwrap_or_else(|| panic!("{k}: {errors:#?}"));
    let signin = key("AKAuthenticationError -7018 < AKAnisetteError -8004 < AKUnderlyingADIErrors -43004");
    assert_eq!(signin["count"], 1);
    assert_eq!(signin["chain"][2]["whose"], "ours");
    assert!(signin["chain"][2]["meaning"].as_str().unwrap().contains("end Anisette provisioning"));
    assert_eq!(key("AKAnisetteError -8004 < AKUnderlyingADIErrors -43004")["count"], 1);
    assert_eq!(key("ADI -43004")["processes"]["akd"], 1);
    assert_eq!(key("ADI -45059")["chain"][0]["whose"], "expected");
    // adid's unsigned code is the negative OSStatus
    assert_eq!(key("adid A4 -45052")["chain"][0]["whose"], "expected");
    assert_eq!(key("ACM -5")["processes"]["ctkd"], 1);
    assert_eq!(key("HTTP 503")["chain"][0]["whose"], "apple");
    // SpringBoard's network error is no account program's
    assert!(!errors.iter().any(|e| e["key"].as_str().unwrap().contains("NSURLErrorDomain")));
}

#[test]
fn music_subscription_errors_keep_the_wrapper_and_group_related_failures() {
    let log = "\
2026-12-30 03:01:20.610127Z itunescloudd[170] Error [test:cloud] Failed to load subscription status for private-example Error Domain=ICError Code=-7403 NSUnderlyingError={Error Domain=AMSErrorDomain Code=100 NSMultipleUnderlyingErrorsKey=(
    Error Domain=AMSErrorDomain Code=2 Password reuse not available for account,
    Error Domain=AMSErrorDomain Code=0)}
2026-12-30 03:01:21.000000Z Music[201] Error [test:cloud] expired token Error Domain=ICError Code=-7402
2026-12-30 03:01:22.000000Z unrelated[202] Error [test:cloud] Error Domain=ICError Code=-7402
";
    let mut scan = Scan::new();
    crate::health::each_text_entry(log.as_bytes(), |t, p, m, r| scan.add(Some(t), p, m, r)).unwrap();
    let json = scan.json(&[]);
    assert!(json["stopped"].is_null());
    assert_eq!(json["chain_entries"], 2);
    let errors = json["errors"].as_array().unwrap();
    let sub = errors.iter().find(|e| e["processes"]["itunescloudd"] == 1).unwrap();
    assert_eq!(sub["key"], "ICError -7403 < AMSErrorDomain 100 < [AMSErrorDomain 2, AMSErrorDomain 0]");
    assert_eq!(sub["related_from"], 2);
    assert_eq!(sub["context"], json!(["Music subscription status", "account state does not support password reuse"]));
    assert_eq!(sub["chain"][1]["meaning"], "Media Services authentication failed");
    assert!(errors.iter().any(|e| e["context"] == json!(["expired token"]) && e["count"] == 1));
    let text = scan.text("test", false);
    assert!(text.contains("Media Services authentication failed"));
    assert!(text.contains("account state does not support password reuse"));
    assert!(!scan.text("test", true).contains("private-example"));
    assert!(!json.to_string().contains("private-example"));
    assert!(!json.to_string().contains("GUID"));
}

#[test]
fn music_route_errors_do_not_change_the_account_sign_in_stage() {
    let mut scan = Scan::new();
    let network = "Error Domain=NSURLErrorDomain Code=-1009";
    scan.add(None, "Music", network, network);
    scan.add(
        None,
        "itunescloudd",
        &format!("ICMusicSubscriptionStatusRequest Error Domain=ICError Code=-7100 {network}"),
        "",
    );
    scan.add(None, "amsaccountsd", "Error Domain=AMSErrorDomain Code=2", "");
    let json = scan.json(&[]);
    assert_eq!(step(&json, "network")["state"], "not seen");
    assert!(json["stopped"].is_null());
    assert_eq!(json["chain_entries"], 2);
    let text = scan.text("test", false);
    assert!(text.contains("ICError -7100 < NSURLErrorDomain -1009: no internet connection"));
    assert!(!text.contains("password reuse"));
    assert!(!text.contains("GUID"));
}

#[test]
fn unrelated_keys_and_simple_profiles_do_not_block_account_sign_in() {
    let mut scan = Scan::new();
    let key = "Error Domain=NSOSStatusErrorDomain Code=-26276";
    scan.add(None, "transparencyd", key, "");
    scan.add(None, "identityservicesd", "ACMContextCreate failed: -5", "");
    scan.add(
        None,
        "amsaccountsd",
        "Simple Profile account synchronization completed. Error Domain=AMSErrorDomain Code=7",
        "",
    );
    scan.add(None, "Music", "Error Domain=AKAuthenticationError Code=-7018", "private-example");
    let json = scan.json(&[]);
    assert!(json["stopped"].is_null());
    assert!(json["music"].is_null());
    assert_eq!(json["chain_entries"], 2);
    assert!(!json.to_string().contains("private-example"));
    scan.add(None, "amsaccountsd", "Error Domain=AMSErrorDomain Code=7", "");
    assert_eq!(scan.json(&[])["stopped"]["step"], "store-account");
    scan.add(None, "akd", key, "");
    assert_eq!(scan.json(&[])["stopped"]["step"], "keychain");
}

#[test]
fn music_reports_daemon_state_and_distinct_failure_entries_without_raw_requests() {
    // An earlier chunk can be decoded after the final "off" state. The UI callback
    // arrives later still and cannot establish a successful library sync.
    let log = "\
2026-12-30 07:52:18.444245Z itunescloudd[166] Default [test:cloud] Updating AirPlay defaults: isAppleMusicSubscriber=1, cloudLibraryIsOn=0
2026-12-30 07:52:02.145000Z itunescloudd[166] Default [test:cloud] Updating AirPlay defaults: isAppleMusicSubscriber=1, cloudLibraryIsOn=1
2026-12-30 07:52:03.100000Z Music[303] Error [test:ui] Request failed for IntentUpdate(intent: ListenNowPageIntent, updateID: private-example)
2026-12-30 07:52:03.110000Z Music[303] Default [test:network] StatusCode: 403; private-example
2026-12-30 07:52:03.120000Z Music[303] Error [test:ui] Update failed: IntentUpdate(intent: ListenNowPageIntent, updateID: private-example)
2026-12-30 07:52:03.130000Z Music[303] Error [test:ui] Update failed: IntentUpdate(intent: SearchLandingPageIntent, updateID: private-example)
2026-12-30 07:52:03.140000Z itunescloudd[166] Default [test:cloud] <ICDMusicUserSocialProfileProvider: private-example> Received response for MusicKit request:
    Error Domain=ICMusicKitServerError Code=40300 Invalid authentication (40300) id=private-example
2026-12-30 07:52:03.160000Z itunescloudd[166] Default [test:cloud] <ICDMusicUserSocialProfileProvider: private-example> Error Domain=ICMusicKitServerError Code=403001
2026-12-30 07:52:06.000000Z akd[146] Error [test:auth] Server throttled request with error (Error Domain=AKAuthenticationError Code=-7120)
2026-12-30 07:52:06.100000Z akd[146] Error [test:auth] Passwordless auth failed: Error Domain=AKAuthenticationError Code=-7120
2026-12-30 07:52:07.000000Z itunescloudd[166] Default [test:cloud] Failed to register device. err=Error Domain=ICError Code=-7101 status code 500
2026-12-30 07:52:09.579265Z itunescloudd[166] Default [test:cloud] Failed to register device. err=Error Domain=ICError Code=-7402
2026-12-30 07:52:09.580284Z itunescloudd[166] Default [test:cloud] Authentication finished for private-example with error=Error Domain=ICCloudClientErrorDomain Code=2022 status=3, authFailureCode=-3
2026-12-30 07:52:09.581310Z itunescloudd[166] Default [test:cloud] Starting to disable cloud library for reason=-3
2026-12-30 07:52:18.579930Z Music[303] Default [test:ui] Successfully enabled Cloud Library
2026-12-30 07:52:19.000000Z unrelated[304] Default [test:other] isAppleMusicSubscriber=0, cloudLibraryIsOn=1
";
    let mut scan = Scan::new();
    crate::health::each_text_entry(log.as_bytes(), |t, p, m, r| scan.add(Some(t), p, m, r)).unwrap();
    let json = scan.json(&[]);
    assert_eq!(
        json["music"],
        json!({
            "last_flags": {"time": "2026-12-30 07:52:18.444245Z", "subscriber": true, "cloud_library_on": false},
            "home_update_failures": 1, "app_http_403": 1, "profile_rejections": 1,
            "registration_failures": 2, "library_auth_failures": 1, "library_disables": 1,
            "authkit_throttles_all_requests": 1,
        })
    );
    let text = scan.text("test", true);
    assert!(text.contains("subscriber=true  cloudLibraryIsOn=false"), "{text}");
    assert!(stopped_line(&text).contains("background checks"));
    assert!(text.contains("2 failure entries"));
    assert!(text.contains("ICMusicKitServerError 40300: MusicKit rejected authentication"));
    assert!(text.contains("ICCloudClientErrorDomain 2022: cloud library authentication failed"));
    assert!(text.contains("2x AKAuthenticationError -7120"));
    assert!(text.contains("Music device registration"));
    assert!(text.contains("HTTP 500"));
    assert!(!text.contains("private-example"));
    assert!(!json.to_string().contains("private-example"));
}

#[test]
fn neither_authkit_throttle_alone_nor_a_music_ui_callback_proves_library_state() {
    let mut scan = Scan::new();
    scan.add(None, "akd", "Server throttled request with error (Error Domain=AKAuthenticationError Code=-7120)", "");
    scan.add(None, "Music", "Successfully enabled Cloud Library", "");
    assert!(scan.json(&[])["music"].is_null());
    assert!(!scan.text("test", true).contains("Apple Music"));
    scan.add(None, "itunescloudd", "Failed to register device. err=Error Domain=ICError Code=-7402", "");
    assert!(scan.json(&[])["music"]["last_flags"].is_null());
    assert!(!scan.text("test", true).contains("cloudLibraryIsOn="));
}

#[test]
fn examples_have_no_account_name() {
    let s = scan();
    let json = s.json(&["test".to_string()]);
    let text = serde_json::to_string(&json).unwrap();
    assert!(!text.contains("someone@example.com"), "{text}");
    assert!(text.contains("<email>"));
    assert!(!s.text("test", true).contains("someone@example.com"));
}

#[test]
fn kernel_lines_are_listed_and_name_their_process() {
    let s = scan();
    let json = s.json(&["test".to_string()]);
    let kernel = json["kernel"].as_array().unwrap();
    assert_eq!(kernel.len(), 2);
    assert!(kernel[0].as_str().unwrap().starts_with("adid[228] IOKit lookup failed: no service"));
    let text = s.text("test", false);
    assert!(text.contains("stopped at: fairplay"), "{text}");
    assert!(text.contains("next: the kernel's software FairPlayIOKit is missing or disabled"), "{text}");
}

#[test]
fn the_ios273_avp_lookup_fails_the_fairplay_step_until_the_service_is_published() {
    let mut s = Scan::new();
    let miss = "[240871.973] xnuhost I ikernel: appleid: fairplayd.H2[188] IOKit lookup failed: no service: <dict><key>IOProviderClass</key><string>AvpFairPlayDriver</string></dict>";
    s.add(None, "kernel", miss, miss);
    let json = s.json(&["avp".to_string()]);
    assert_eq!(json["stopped"]["step"], "fairplay");
    assert_eq!(json["stopped"]["whose"], "ours");
    assert!(json["stopped"]["next"].as_str().unwrap().contains("AvpFairPlayDriver"));

    let mut ok = Scan::new();
    for line in [
        "[240854.315] xnuhost I ikernel: oneios-fairplay: FairPlayIOKit started in software (device-identity root, model=iPhone18,2)",
        "[240854.320] xnuhost I ikernel: oneios-fairplay: AvpFairPlayDriver published (fairplayd.H2's AVP lookup, opens AvpFairPlayUserClient)",
    ] {
        ok.add(None, "kernel", line, line);
    }
    let json = ok.json(&["avp-ok".to_string()]);
    assert!(json.get("stopped").unwrap().is_null());
    assert_eq!(step(&json, "fairplay")["state"], "ok");
}

#[test]
fn a_log_without_the_chain_says_to_sign_in_first() {
    let mut scan = Scan::new();
    scan.add(None, "kernel", "[ 1.0] xnuhost I thermal: nothing here", "");
    let text = scan.text("x", false);
    assert!(text.contains("nothing of the Apple ID chain"), "{text}");
    assert!(scan.json(&[]).get("stopped").unwrap().is_null());
}

#[test]
fn plain_and_ioslog_text_files_are_read_together() {
    let dir = std::env::temp_dir().join(format!("oneios-appleid-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ioslog = dir.join("ioslog.txt");
    let xnuhost = dir.join("xnuhost.log");
    std::fs::write(&ioslog, IOSLOG).unwrap();
    std::fs::write(&xnuhost, XNUHOST).unwrap();
    let out = dir.join("appleid.txt");
    let json_out = dir.join("appleid.json");
    let sources = vec![ioslog.display().to_string(), xnuhost.display().to_string()];
    let stopped = write(&sources, &out, &json_out).unwrap();
    assert!(stopped.starts_with("stopped at: fairplay"), "{stopped}");
    let json: Value = serde_json::from_str(&std::fs::read_to_string(&json_out).unwrap()).unwrap();
    assert_eq!(json["entries"], 14);
    assert_eq!(json["kernel"].as_array().unwrap().len(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}
