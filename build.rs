fn main() {
    // libwebrtc (via the `livekit` SDK) ships Objective-C *categories* — e.g. the
    // `NSString(AbslStringView)` helpers its video encoder factory calls. The Apple linker
    // drops object files that contain only categories unless `-ObjC` is passed, so without
    // this the first call into one aborts the process with:
    //
    //   +[NSString stringForAbslStringView:]: unrecognized selector sent to class
    //
    // It fires during PeerConnectionFactory construction, i.e. the moment voice is used.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-ObjC");
    }
}
