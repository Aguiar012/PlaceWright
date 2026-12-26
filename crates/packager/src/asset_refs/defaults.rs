//! The defaults library: our own original for each of the images and sounds Roblox ships
//! with its programs that games name, by `rbxasset://` references.
//!
//! [`ORIGINALS`] is the whole of it. An original of the library goes into a pack only when
//! a place, a script or a model of the game names a default it stands for. To add one, put
//! its file in `assets/defaults`, drawn or made by the scripts in `assets/source`, and give
//! it a row here with what it stands for. To have one stand for more, add the name to its
//! row.

use std::borrow::Cow;

use placewright_pack::{ids, Kind};

/// One original, and the defaults it stands for.
pub struct Original {
    /// Its content id.
    pub id: &'static str,
    /// What it is, for one of the library, which a pack has to be given: see [`bytes`].
    /// `None` for one of the engine's own, which every pack has.
    pub kind: Option<Kind>,
    /// The defaults, each as it is written after `rbxasset://`, less its extension.
    pub stands_for: &'static [&'static str],
}

/// The kind of the original with this content id, if it is one a pack has to be given.
pub(crate) fn kind(id: &str) -> Option<Kind> {
    ORIGINALS.iter().find(|original| original.id == id)?.kind
}

/// The file of an original of the library, by its content id. Every use of the files comes
/// through here, so where they are kept is this function's alone to know.
pub fn bytes(id: &str) -> Result<Cow<'static, [u8]>, String> {
    let found = FILES.iter().flatten().find(|(name, _)| *name == id);
    found
        .map(|(_, bytes)| Cow::Borrowed(*bytes))
        .ok_or_else(|| format!("the defaults library has no file for {id}"))
}

/// What two ways of writing one default have in common: its case, its extension, which way
/// its slashes lean and the mark of a sharper copy, `@2x`, make no difference. `None` for a
/// reference to anything else.
pub(crate) fn key(reference: &str) -> Option<String> {
    let path = ids::file_of(reference)?.to_ascii_lowercase();
    let path = path.strip_prefix("rbxasset/")?;
    let plain = ["@2x", "@3x"]
        .iter()
        .find_map(|mark| path.strip_suffix(mark));
    Some(plain.unwrap_or(path).to_owned())
}

/// The original of the library that stands for a reference.
pub fn stands_for(reference: &str) -> Option<&'static Original> {
    let key = key(reference)?;
    let named = |original: &&Original| {
        let mut names = original.stands_for.iter();
        names.any(|name| name.eq_ignore_ascii_case(&key))
    };
    ORIGINALS.iter().find(named)
}

/// Rows of an original and what it stands for: `image` and `sound` are files of
/// `assets/defaults`, less their extension, and `engine` is the content id, less its scheme,
/// of what every pack has.
macro_rules! originals {
    ($($from:ident $name:literal: $($default:literal),+;)*) => {
        /// Every original. Those of `placewright_assets::content` that stand for a default in
        /// every pack, as the sky, are not here again.
        pub const ORIGINALS: &[Original] = &[$(Original {
            id: originals!(@id $from $name),
            kind: originals!(@kind $from),
            stands_for: &[$($default),+],
        }),*];

        /// The file of each, by its content id.
        const FILES: &[Option<(&str, &[u8])>] = &[$(originals!(@file $from $name)),*];
    };
    (@id engine $name:literal) => { concat!("placewright://", $name) };
    (@id $from:ident $name:literal) => { concat!("placewright://defaults/", $name) };
    (@kind engine) => { None };
    (@kind image) => { Some(Kind::Image) };
    (@kind sound) => { Some(Kind::Sound) };
    (@file engine $name:literal) => { None };
    (@file image $name:literal) => { originals!(@embed image $name, ".png") };
    (@file sound $name:literal) => { originals!(@embed sound $name, ".wav") };
    (@embed $from:ident $name:literal, $end:literal) => {
        Some((
            originals!(@id $from $name),
            include_bytes!(concat!("../../../../assets/defaults/", $name, $end)),
        ))
    };
}

originals! {
    // Sounds: those of a character.
    engine "sounds/death": "sounds/oof", "sounds/Kid saying Ouch";
    engine "sounds/falling": "sounds/action_falling";
    engine "sounds/running": "sounds/action_footsteps_plastic", "sounds/bfsl-minifigfoots1",
        "sounds/bfsl-minifigfoots2";
    engine "sounds/getting_up": "sounds/action_get_up";
    engine "sounds/jumping": "sounds/action_jump";
    engine "sounds/landing": "sounds/action_jump_land";
    engine "sounds/swimming": "sounds/action_swim";
    engine "sounds/splash": "sounds/impact_water";
    // Sounds: the rest.
    sound "sounds/explosion": "sounds/impact_explosion_03";
    sound "sounds/collide": "sounds/collide";
    sound "sounds/rocket": "sounds/Rocket shot";
    sound "sounds/tick": "sounds/volume_slider";
    sound "sounds/click": "sounds/button";
    sound "sounds/switch": "sounds/switch", "sounds/SWITCH3";
    sound "sounds/click-fast": "sounds/clickfast";
    sound "sounds/ping": "sounds/electronicpingshort";
    sound "sounds/flash": "sounds/flashbulb";
    sound "sounds/swoosh": "sounds/swoosh";
    sound "sounds/sword-slash": "sounds/swordslash";
    sound "sounds/sword-lunge": "sounds/swordlunge";
    sound "sounds/sword-draw": "sounds/unsheath";
    sound "sounds/page": "sounds/pageturn";
    sound "sounds/bass": "sounds/bass";
    sound "sounds/rubber-band": "sounds/Rubber band", "sounds/Rubber band sling shot";
    sound "sounds/snap": "sounds/snap";
    sound "sounds/hit": "sounds/hit";
    sound "sounds/splat": "sounds/splat";
    sound "sounds/kerplunk": "sounds/Kerplunk";
    sound "sounds/glass-break": "sounds/glassbreak";
    sound "sounds/victory": "sounds/victory";
    // One material striking another takes the sound of the one named first.
    sound "sounds/knock-wood": "sounds/woodgrass", "sounds/woodgrass2", "sounds/woodgrass3",
        "sounds/woodice", "sounds/woodice2", "sounds/woodice3", "sounds/woodmetal",
        "sounds/woodmetal2", "sounds/woodmetal3", "sounds/woodplastic", "sounds/woodplastic2",
        "sounds/woodplastic3", "sounds/woodstone", "sounds/woodstone2", "sounds/woodstone3",
        "sounds/woodwood", "sounds/woodwood2", "sounds/woodwood3";
    sound "sounds/knock-grass": "sounds/grass", "sounds/grass2", "sounds/grass3",
        "sounds/grassstone", "sounds/grassstone2", "sounds/grassstone3";
    sound "sounds/knock-ice": "sounds/ice", "sounds/ice2", "sounds/ice3", "sounds/icegrass",
        "sounds/icegrass2", "sounds/icegrass3", "sounds/icemetal", "sounds/icemetal2",
        "sounds/icemetal3", "sounds/icestone", "sounds/icestone2", "sounds/icestone3";
    sound "sounds/knock-metal": "sounds/metal", "sounds/metal2", "sounds/metal3",
        "sounds/metalgrass", "sounds/metalgrass2", "sounds/metalgrass3", "sounds/metalstone",
        "sounds/metalstone2", "sounds/metalstone3";
    sound "sounds/knock-plastic": "sounds/plasticgrass", "sounds/plasticgrass2",
        "sounds/plasticgrass3", "sounds/plasticice", "sounds/plasticice2", "sounds/plasticice3",
        "sounds/plasticmetal", "sounds/plasticmetal2", "sounds/plasticmetal3",
        "sounds/plasticplastic", "sounds/plasticplastic2", "sounds/plasticplastic3",
        "sounds/plasticstone", "sounds/plasticstone2", "sounds/plasticstone3";
    sound "sounds/knock-stone": "sounds/stone", "sounds/stone2", "sounds/stone3";

    // Particles.
    engine "effects/fire": "textures/particles/fire_alpha",
        "textures/particles/legacy_fire_alpha_color";
    engine "effects/smoke": "textures/particles/explosion01_smoke_main",
        "textures/particles/explosion01_smoke_alpha";
    engine "effects/sparkle": "textures/sparkle";
    engine "effects/blast": "textures/explosion", "textures/particles/explosion_alpha",
        "textures/particles/explosion01_core_main", "textures/particles/explosion01_core_alpha";
    engine "effects/glow": "textures/glow", "textures/particles/common_alpha",
        "textures/ui/VR/notifier_glow", "textures/ui/InGameMenu/BackgroundGlow";
    image "particles/shockwave": "textures/particles/explosion01_shockwave_main";
    image "particles/implosion": "textures/particles/explosion01_implosion_main";
    image "particles/sparks": "textures/particles/fire_sparks_main";
    image "particles/shell": "textures/particles/forcefield_alpha",
        "textures/particles/forcefield_glow_main", "textures/particles/forcefield_glow_alpha";
    image "particles/vortex": "textures/particles/forcefield_vortex_main";
    image "particles/square": "textures/particles/SquareParticle";
    image "particles/dot": "textures/ui/traildot", "textures/ui/waypoint";
    image "particles/ramp-fire": "textures/particles/fire_color",
        "textures/particles/fire_sparks_color", "textures/particles/explosion_color",
        "textures/particles/explosion01_implosion_color";
    image "particles/ramp-smoke": "textures/particles/smoke_color",
        "textures/particles/explosion01_smoke_color_new";
    image "particles/ramp-sparkles": "textures/particles/sparkles_color";
    image "particles/ramp-field": "textures/particles/forcefield_glow_color",
        "textures/particles/forcefield_vortex_color";

    // Pointers.
    image "cursors/arrow": "textures/ArrowCursor", "textures/advCursor-default",
        "textures/advCursor-white", "textures/Cursors/KeyboardMouse/ArrowCursor",
        "textures/ui/VirtualCursor/cursorArrow", "SystemCursors/Arrow";
    image "cursors/arrow-far": "textures/ArrowFarCursor",
        "textures/Cursors/KeyboardMouse/ArrowFarCursor";
    image "cursors/hand": "SystemCursors/PointingHand";
    image "cursors/hand-open": "textures/advCursor-openedHand",
        "textures/Cursors/DragDetector/HoverCursor", "SystemCursors/OpenHand";
    image "cursors/hand-closed": "textures/DragCursor", "textures/advClosed-hand",
        "textures/Cursors/DragDetector/ActivatedCursor", "SystemCursors/ClosedHand";
    image "cursors/gun": "textures/GunCursor";
    image "cursors/gun-wait": "textures/GunWaitCursor";
    image "cursors/mouse-lock": "textures/MouseLockedCursor";
    image "cursors/cross": "textures/Cursors/CrossMouseIcon", "SystemCursors/Cross";
    image "cursors/text": "textures/IBeamCursor", "textures/Cursors/KeyboardMouse/IBeamCursor",
        "textures/Cursors/Gamepad/IBeamCursor", "SystemCursors/IBeam";
    image "cursors/ring": "textures/Cursors/Gamepad/Pointer",
        "textures/ui/VirtualCursor/cursorDefault";
    image "cursors/ring-pressed": "textures/Cursors/Gamepad/PointerOver",
        "textures/ui/VirtualCursor/cursorHover", "textures/ui/VirtualCursor/cursorPressed";
    image "cursors/wait": "SystemCursors/Wait", "SystemCursors/Busy";
    image "cursors/forbidden": "SystemCursors/Forbidden";
    image "cursors/size-ns": "SystemCursors/SizeNS", "SystemCursors/SplitNS";
    image "cursors/size-ew": "SystemCursors/SizeEW", "SystemCursors/SplitEW";
    image "cursors/size-nesw": "SystemCursors/SizeNESW";
    image "cursors/size-nwse": "SystemCursors/SizeNWSE";
    image "cursors/size-all": "textures/advancedMove", "SystemCursors/SizeAll";

    // Arrows.
    image "icons/arrow-up": "textures/ui/MenuBar/arrow_up", "textures/WindControl/ArrowUp",
        "textures/ui/Backpack/ScrollUpArrow";
    image "icons/arrow-down": "textures/ui/MenuBar/arrow_down", "textures/WindControl/ArrowDown",
        "textures/ui/Backpack/ScrollDownArrow", "textures/ui/Settings/LeaveGame/artAssets_DownArrow";
    image "icons/arrow-left": "textures/ui/MenuBar/arrow_left", "textures/ui/Lobby/Icons/back_icon",
        "textures/ui/InspectMenu/caret_tail_left",
        "textures/DeveloperFramework/icon_backward";
    image "icons/arrow-right": "textures/ui/MenuBar/arrow_right",
        "textures/DeveloperFramework/icon_forward";
    image "icons/triangle-up": "textures/triangle", "textures/smallTriangle",
        "textures/ui/scrollbuttonUp", "textures/ui/scrollbuttonUp_dn",
        "textures/ui/scrollbuttonUp_ds", "textures/ui/scrollbuttonUp_ovr",
        "textures/ui/Lobby/Buttons/scroll_up", "textures/AnimationEditor/icon_whitetriangle_up",
        "textures/AnimationEditor/img_triangle";
    image "icons/triangle-down": "textures/collapsibleArrowDown", "textures/menuDownArrow",
        "textures/ui/dropdown_arrow", "textures/ui/MenuBar/dropdown-arrow",
        "textures/ui/Settings/DropDown/DropDown", "textures/ui/LegacyRbxGui/ComboBoxArrow",
        "textures/ui/scrollbuttonDown", "textures/ui/scrollbuttonDown_dn",
        "textures/ui/scrollbuttonDown_ds", "textures/ui/scrollbuttonDown_ovr",
        "textures/ui/Lobby/Buttons/scroll_down", "textures/ui/AvatarContextMenu_Arrow",
        "textures/DeveloperFramework/button_arrow_down",
        "textures/DeveloperFramework/Table/sort_arrow",
        "textures/AnimationEditor/button_hierarchy_opened",
        "textures/AnimationEditor/icon_whitetriangle_down";
    image "icons/triangle-left": "textures/ui/Lobby/Buttons/scroll_left",
        "textures/ui/Settings/Slider/Left", "textures/ui/Settings/Slider/Less",
        "textures/DeveloperFramework/PageNavigation/button_control_previous",
        "textures/AnimationEditor/button_control_previous",
        "textures/AnimationEditor/button_control_reverseplay";
    image "icons/triangle-right": "textures/collapsibleArrowRight",
        "textures/ui/Lobby/Buttons/scroll_right", "textures/ui/Settings/Slider/Right",
        "textures/ui/Settings/Slider/More", "textures/DeveloperFramework/arrow_right",
        "textures/DeveloperFramework/button_arrow_right",
        "textures/DeveloperFramework/PageNavigation/button_control_next",
        "textures/AnimationEditor/button_control_next",
        "textures/AnimationEditor/button_hierarchy_closed";
    image "icons/undo": "textures/StudioSharedUI/Undo";
    image "icons/rotate": "textures/rotationArrow", "textures/ui/Settings/Help/RotateCameraGesture",
        "textures/ui/Input/IntroCamera", "textures/AnimationEditor/button_loop";
    image "icons/reset": "textures/ui/ResetIcon", "textures/ui/Settings/Help/ResetIcon",
        "textures/ui/VR/recenter", "textures/ui/VR/Radial/Icons/Recenter",
        "textures/AnimationEditor/FaceCaptureUI/ReRecordButton";
    image "icons/move": "textures/translateIcon", "textures/translateIconDark", "textures/ui/move",
        "textures/ui/Input/IntroMove";
    image "icons/pinch": "textures/ui/Input/IntroCameraPinch",
        "textures/ui/Settings/Help/ZoomGesture";
    image "icons/tap": "textures/ui/Controls/TouchTapIcon",
        "textures/ui/Settings/Help/UseToolGesture";

    // Marks and what a button does.
    image "icons/close": "textures/ui/CloseButton", "textures/ui/CloseButton_dn",
        "textures/ui/Backpack_Close", "textures/ui/InspectMenu/x", "textures/ui/LegacyRbxGui/x",
        "textures/ui/LegacyRbxGui/CloseButton", "textures/ui/Capture/CloseButton",
        "textures/ui/ScreenshotHud/Close", "textures/ui/TopBar/close",
        "textures/ui/Keyboard/close_button_icon", "textures/ui/VR/closeButtonPadded",
        "textures/ui/PlayerList/Clear", "textures/SelfView/SelfView_icon_close",
        "textures/loading/cancelButton", "textures/StudioSharedUI/close",
        "textures/StudioSharedUI/clear", "textures/StudioSharedUI/clear-hover",
        "textures/StudioSharedUI/preview_clear", "textures/DeveloperFramework/close",
        "textures/DeveloperFramework/AssetPreview/close_button",
        "textures/DeveloperFramework/StudioTheme/clear",
        "textures/DeveloperFramework/StudioTheme/clear_hover",
        "textures/AnimationEditor/Close", "textures/AnimationEditor/icon_close",
        "textures/AnimationEditor/btn_clearText", "textures/AnimationEditor/button_popup_close",
        "textures/AnimationEditor/FaceCaptureUI/CloseButton";
    image "icons/check": "textures/ui/PlayerList/Accept", "textures/ui/PlayerList/AcceptButton",
        "textures/ui/PlayerList/SelectOn", "textures/StudioSharedUI/ready",
        "textures/AnimationEditor/Checkmark", "textures/AnimationEditor/icon_checkmark";
    image "icons/success": "textures/VRStatus/ok", "textures/StudioSharedUI/statusSuccess",
        "textures/ui/LegacyRbxGui/popup_greenCheckCircle";
    image "icons/cross-red": "textures/ui/LegacyRbxGui/popup_redx";
    image "icons/plus": "textures/AnimationEditor/icon_add", "textures/AnimationEditor/btn_expand",
        "textures/AnimationEditor/button_expand";
    image "icons/minus": "textures/MenuBar/icon_minimize", "textures/ui/MenuBar/icon_minimize",
        "textures/AnimationEditor/btn_collapse", "textures/AnimationEditor/button_collapse";
    image "icons/maximize": "textures/MenuBar/icon_maximize", "textures/ui/MenuBar/icon_maximize",
        "textures/StudioSharedUI/preview_expand";
    image "icons/search": "textures/ui/SearchIcon", "textures/StudioSharedUI/search",
        "textures/StudioSharedUI/search-v2", "textures/AnimationEditor/button_search",
        "textures/AnimationEditor/button_zoom", "textures/DeveloperFramework/StudioTheme/search_12",
        "textures/DeveloperFramework/StudioTheme/search_16",
        "textures/DeveloperFramework/StudioTheme/search_20";
    image "icons/menu": "textures/ui/Menu/Hamburger", "textures/ui/Menu/HamburgerDown",
        "textures/ui/Menu/hamburger3D", "textures/ui/VR/hamburger", "textures/StudioSharedUI/menu",
        "textures/MenuBar/icon_menu", "textures/ui/MenuBar/icon_menu",
        "textures/ui/Settings/Radial/Menu";
    image "icons/more": "textures/ui/TopBar/moreOff", "textures/ui/TopBar/moreOn",
        "textures/ui/MenuBar/icon_more", "textures/StudioSharedUI/MeatballMenu",
        "textures/chatBubble_bot_notifyGray_dotDotDot",
        "textures/DeveloperFramework/AssetPreview/more", "textures/AnimationEditor/icon_showmore",
        "textures/AnimationEditor/FaceCaptureUI/MoreButton";
    image "icons/more-vertical": "textures/StudioSharedUI/KebabMenu";
    image "icons/gear": "textures/ui/Gear", "textures/ui/Gear_dn",
        "textures/ui/LegacyRbxGui/configIcon", "textures/ui/Settings/MenuBarIcons/GameSettingsTab",
        "textures/AnimationEditor/btn_manage";
    image "icons/warning": "textures/ui/WarningIcon", "textures/ui/InspectMenu/ico_alert_tilt",
        "textures/ui/Settings/Radial/Alert", "textures/StudioSharedUI/statusWarning",
        "textures/AnimationEditor/icon_warning", "textures/AnimationEditor/icon_dark_warning",
        "textures/AnimationEditor/icon_warning_ik", "textures/VRStatus/warning";
    image "icons/warning-yellow": "textures/ui/LegacyRbxGui/popup_warnTriangle";
    image "icons/error": "textures/ui/ErrorIcon", "textures/ui/ErrorIconSmall",
        "textures/ui/Emotes/ErrorIcon", "textures/VRStatus/error",
        "textures/StudioSharedUI/alert_error", "textures/StudioSharedUI/alert_error_withbg",
        "textures/AnimationEditor/icon_error";
    image "icons/help": "textures/ui/dialog_purpose_help", "textures/StudioSharedUI/Help",
        "textures/ui/Settings/MenuBarIcons/HelpTab";
    image "icons/checkbox": "textures/FaceControlsEditor/checkbox_unchecked",
        "textures/DeveloperFramework/checkbox_unchecked_dark",
        "textures/DeveloperFramework/checkbox_unchecked_light",
        "textures/DeveloperFramework/checkbox_unchecked_hover_dark",
        "textures/DeveloperFramework/checkbox_unchecked_hover_light",
        "textures/DeveloperFramework/checkbox_unchecked_disabled_dark",
        "textures/DeveloperFramework/checkbox_unchecked_disabled_light",
        "textures/AnimationEditor/ic-checkbox-off";
    image "icons/checkbox-checked": "textures/FaceControlsEditor/checkbox_checked",
        "textures/DeveloperFramework/checkbox_checked_dark",
        "textures/DeveloperFramework/checkbox_checked_light",
        "textures/DeveloperFramework/checkbox_checked_disabled_dark",
        "textures/DeveloperFramework/checkbox_checked_disabled_light",
        "textures/AnimationEditor/ic-checkbox-active";
    image "icons/checkbox-mixed": "textures/DeveloperFramework/checkbox_indeterminate_dark",
        "textures/DeveloperFramework/checkbox_indeterminate_light";
    image "icons/trash": "textures/AnimationEditor/btn_delete", "textures/AnimationEditor/icon_delete",
        "textures/AnimationEditor/icon_delete_disabled";
    image "icons/pencil": "textures/AnimationEditor/btn_edit";
    image "icons/lock": "textures/AnimationEditor/button_lock";
    image "icons/filter": "textures/StudioSharedUI/filter";
    image "icons/sort": "textures/StudioSharedUI/sort";
    image "icons/list": "textures/MaterialFramework/List", "textures/StudioSharedUI/list";
    image "icons/grid": "textures/MaterialFramework/Grid", "textures/StudioSharedUI/grid";
    image "icons/spinner": "textures/loading/loadingCircle", "textures/DarkThemeLoadingCircle",
        "textures/LightThemeLoadingCircle", "textures/ui/LoadingScreen/LoadingSpinner";
    image "icons/divider": "textures/MenuBar/divider", "textures/ui/MenuBar/divider";
    image "icons/diamond": "textures/AnimationEditor/img_key_inner",
        "textures/AnimationEditor/icon_keyIndicator";
    image "icons/dot": "textures/smallWhiteCircle", "textures/StudioSharedUI/dot",
        "textures/ui/Slider", "textures/ui/Slider_dn", "textures/ui/Slider_sel",
        "textures/DeveloperFramework/slider_knob", "textures/DeveloperFramework/slider_knob_light",
        "textures/AnimationEditor/Circle";

    // Media.
    image "icons/play": "textures/DeveloperFramework/MediaPlayerControls/play_button",
        "textures/AnimationEditor/button_control_play";
    image "icons/pause": "textures/DeveloperFramework/MediaPlayerControls/pause_button";
    image "icons/stop": "textures/AnimationEditor/FaceCaptureUI/StopRecordButton";
    image "icons/skip-end": "textures/AnimationEditor/button_control_end",
        "textures/AnimationEditor/button_control_lastframe",
        "textures/DeveloperFramework/PageNavigation/button_control_end";
    image "icons/skip-start": "textures/AnimationEditor/button_control_start",
        "textures/AnimationEditor/button_control_firstframe",
        "textures/DeveloperFramework/PageNavigation/button_control_start";
    image "icons/record": "textures/ui/RecordDown", "textures/ui/Capture/Shutter",
        "textures/ui/Capture/ShutterPressed", "textures/ui/Settings/MenuBarIcons/RecordTab",
        "textures/AnimationEditor/button_control_record";
    image "icons/camera": "textures/ui/ScreenshotHud/Camera", "textures/ui/Camera/CameraToastIcon",
        "textures/ui/Settings/MenuBarIcons/CaptureTab";
    image "icons/video": "textures/SelfView/SelfView_icon_camera_enabled",
        "textures/StudioSharedUI/videos";
    image "icons/video-off": "textures/SelfView/SelfView_icon_camera_disabled";
    image "icons/microphone": "textures/ui/Keyboard/mic_icon",
        "textures/SelfView/SelfView_icon_mic_enabled", "textures/ui/Settings/Players/Unmute",
        "textures/ui/Settings/Players/Unmuted-White";
    image "icons/microphone-off": "textures/SelfView/SelfView_icon_mic_disabled",
        "textures/ui/Settings/Players/Muted";
    image "icons/speaker": "textures/StudioSharedUI/audio";
    image "icons/image": "textures/StudioSharedUI/images";

    // The menus, the bars and the people in them.
    image "icons/home": "textures/MenuBar/icon_home", "textures/ui/MenuBar/icon_home",
        "textures/ui/homeButton", "textures/ui/Settings/MenuBarIcons/HomeTab";
    image "icons/backpack": "textures/MenuBar/icon__backpack", "textures/ui/MenuBar/icon__backpack",
        "textures/ui/Backpack/Backpack", "textures/ui/Backpack/Backpack_Down",
        "textures/ui/Backpack_Open", "textures/ui/TopBar/inventoryOff",
        "textures/ui/TopBar/inventoryOn", "textures/ui/Settings/Radial/Backpack",
        "textures/ui/VR/Radial/Icons/Backpack";
    image "icons/chat": "textures/MenuBar/icon_chat", "textures/ui/MenuBar/icon_chat",
        "textures/ui/Chat/Chat", "textures/ui/Chat/ChatDown", "textures/ui/Chat/ChatFlip",
        "textures/ui/Chat/ChatDownFlip", "textures/ui/Chat/ToggleChat",
        "textures/ui/Chat/ToggleChatDown", "textures/ui/Chat/ToggleChatFlip",
        "textures/ui/Chat/ToggleChatDownFlip", "textures/ui/TopBar/chatOff",
        "textures/ui/TopBar/chatOn", "textures/ui/Settings/Radial/Chat", "textures/ui/VR/chat",
        "textures/ui/chat_teamButton";
    image "icons/smile": "textures/MenuBar/icon_emote", "textures/ui/MenuBar/icon_emote",
        "textures/ui/TopBar/emotesOff", "textures/ui/TopBar/emotesOn",
        "textures/ui/Emotes/EmotesIcon", "textures/ui/Emotes/EmotesRadialIcon",
        "textures/SelfView/SelfView_icon_faceToggle_on";
    image "icons/leaderboard": "textures/MenuBar/icon_leaderboard",
        "textures/ui/MenuBar/icon_leaderboard", "textures/ui/TopBar/leaderboardOff",
        "textures/ui/TopBar/leaderboardOn", "textures/ui/Settings/Radial/PlayerList";
    image "icons/leave": "textures/MenuBar/icon_leave", "textures/ui/MenuBar/icon_leave",
        "textures/ui/MenuBar/icon_leave_highlighted", "textures/ui/Settings/Help/LeaveIcon",
        "textures/ui/Settings/Radial/Leave";
    image "icons/shield": "textures/ui/MenuBar/icon_safety_on", "textures/ui/PlayerList/AdminIcon",
        "textures/ui/icon_admin-16";
    image "icons/shield-off": "textures/ui/MenuBar/icon_safety_off";
    image "icons/person": "textures/StudioSharedUI/default_user",
        "textures/StudioSharedUI/avatarMask", "textures/ui/PlayerList/ViewAvatar";
    image "icons/people": "textures/StudioSharedUI/default_group",
        "textures/ui/PlayerList/FriendIcon", "textures/ui/Settings/Players/FriendIcon",
        "textures/ui/Settings/MenuBarIcons/PlayersTabIcon", "textures/ui/icon_friends_16",
        "textures/ui/icon_mutualfollowing-16";
    image "icons/person-add": "textures/ui/PlayerList/AddFriend", "textures/ui/PlayerList/NewFollowing",
        "textures/ui/PlayerList/FollowingIcon", "textures/ui/Settings/Players/AddFriendIcon",
        "textures/ui/icon_friendrequestsent_16", "textures/ui/icon_friendrequestrecieved-16",
        "textures/ui/icon_follower-16", "textures/ui/icon_following-16";
    image "icons/person-remove": "textures/ui/PlayerList/UnFriend";
    image "icons/block": "textures/ui/PlayerList/Block", "textures/ui/PlayerList/BlockedIcon",
        "textures/ui/Settings/Players/BlockIcon", "textures/ui/Settings/Players/Blocked";
    image "icons/flag": "textures/ui/PlayerList/Report",
        "textures/ui/Settings/Players/ReportFlagIcon",
        "textures/ui/Settings/MenuBarIcons/ReportAbuseTab",
        "textures/DeveloperFramework/AssetPreview/Flag",
        "textures/DeveloperFramework/AssetPreview/flag_rounded";
    image "icons/bell": "textures/ui/PlayerList/NotificationOn", "textures/ui/VR/notifications";
    image "icons/bell-off": "textures/ui/PlayerList/NotificationOff";
    image "icons/crown": "textures/ui/PlayerList/OwnerIcon", "textures/ui/icon_placeowner";
    image "icons/star": "textures/ui/PlayerList/StarIcon", "textures/ui/icon_star-16",
        "textures/ui/InspectMenu/ico_favorite", "textures/ui/dialog_purpose_quest",
        "textures/DeveloperFramework/Favorites/star_filled";
    image "icons/star-outline": "textures/ui/InspectMenu/ico_favorite_off",
        "textures/DeveloperFramework/Favorites/star_stroke",
        "textures/DeveloperFramework/Favorites/star_stroke_white";
    image "icons/eye": "textures/ui/InspectMenu/ico_inspect", "textures/ui/vr_active",
        "textures/ui/vr_idle";
    image "icons/coin": "textures/icon_ROBUX", "textures/ui/RobuxIcon", "textures/ui/TixIcon",
        "textures/ui/common/robux", "textures/ui/common/robux_color",
        "textures/ui/common/robux_small", "textures/ui/InspectMenu/ico_robux",
        "textures/ui/clb_robux_20", "textures/ui/dialog_purpose_shop";
    image "icons/gem": "textures/ui/PlayerList/PremiumIcon", "textures/ui/PurchasePrompt/Premium",
        "textures/ui/icon_premium-16";
    image "icons/globe": "textures/ui/icon_localization-16";
    image "icons/no-connection": "textures/ui/NetworkPause/no connection";
    image "icons/mouse-lock": "textures/ui/mouseLock_off";
    image "icons/mouse-lock-on": "textures/ui/mouseLock_on";
    image "icons/pin": "textures/AnimationEditor/icon_pin", "textures/Cursors/FocusLocation";
    image "icons/thumb-up": "textures/DeveloperFramework/Votes/rating_small",
        "textures/DeveloperFramework/Votes/rating_up_gray",
        "textures/DeveloperFramework/Votes/rating_up_green",
        "textures/DeveloperFramework/Votes/rating_up_white";
    image "icons/thumb-down": "textures/DeveloperFramework/Votes/rating_down_red";
    image "icons/folder": "textures/StudioSharedUI/folder";
    image "icons/package": "textures/StudioSharedUI/packages", "textures/StudioSharedUI/models",
        "textures/StudioSharedUI/meshes", "textures/DeveloperFramework/AssetPreview/package";
    image "icons/script": "textures/StudioSharedUI/scripts", "textures/ui/PlayerList/developer";
    image "icons/controller": "textures/ui/InGameMenu/GenericController",
        "textures/ui/InGameMenu/XboxController", "textures/ui/Settings/Help/GenericController",
        "textures/ui/Settings/Help/PlatformController", "textures/ui/Settings/Help/XboxController";

    // The buttons of a controller.
    image "buttons/letter-a": "textures/ui/Controls/xboxA",
        "textures/ui/Controls/XboxController/ButtonA", "textures/ui/Controls/DefaultController/ButtonA",
        "textures/ui/Controls/DesignSystem/ButtonA", "textures/ui/Settings/Help/AButtonDark",
        "textures/ui/Settings/Help/AButtonLight", "textures/ui/Settings/Help/AButtonLightSmall";
    image "buttons/letter-b": "textures/ui/Controls/xboxB",
        "textures/ui/Controls/XboxController/ButtonB", "textures/ui/Controls/DefaultController/ButtonB",
        "textures/ui/Controls/DesignSystem/ButtonB", "textures/ui/Settings/Help/BButtonDark",
        "textures/ui/Settings/Help/BButtonLight";
    image "buttons/letter-x": "textures/ui/Controls/xboxX",
        "textures/ui/Controls/XboxController/ButtonX", "textures/ui/Controls/DefaultController/ButtonX",
        "textures/ui/Controls/DesignSystem/ButtonX", "textures/ui/Settings/Help/XButtonDark",
        "textures/ui/Settings/Help/XButtonLight";
    image "buttons/letter-y": "textures/ui/Controls/xboxY",
        "textures/ui/Controls/XboxController/ButtonY", "textures/ui/Controls/DefaultController/ButtonY",
        "textures/ui/Controls/DesignSystem/ButtonY", "textures/ui/Settings/Help/YButtonDark",
        "textures/ui/Settings/Help/YButtonLight";
    image "buttons/lb": "textures/ui/Controls/xboxLB", "textures/ui/Controls/XboxController/ButtonLB";
    image "buttons/rb": "textures/ui/Controls/xboxRB", "textures/ui/Controls/XboxController/ButtonRB";
    image "buttons/lt": "textures/ui/Controls/xboxLT", "textures/ui/Controls/XboxController/ButtonLT";
    image "buttons/rt": "textures/ui/Controls/xboxRT", "textures/ui/Controls/XboxController/ButtonRT";
    image "buttons/stick-ls": "textures/ui/Controls/xboxLS",
        "textures/ui/Controls/XboxController/ButtonLS";
    image "buttons/stick-rs": "textures/ui/Controls/xboxRS",
        "textures/ui/Controls/XboxController/ButtonRS";
    image "buttons/l1": "textures/ui/Controls/DefaultController/ButtonL1",
        "textures/ui/Controls/PlayStationController/ButtonL1",
        "textures/ui/Controls/DesignSystem/ButtonL1";
    image "buttons/r1": "textures/ui/Controls/DefaultController/ButtonR1",
        "textures/ui/Controls/PlayStationController/ButtonR1",
        "textures/ui/Controls/DesignSystem/ButtonR1";
    image "buttons/l2": "textures/ui/Controls/DefaultController/ButtonL2",
        "textures/ui/Controls/PlayStationController/ButtonL2",
        "textures/ui/Controls/DesignSystem/ButtonL2";
    image "buttons/r2": "textures/ui/Controls/DefaultController/ButtonR2",
        "textures/ui/Controls/PlayStationController/ButtonR2",
        "textures/ui/Controls/DesignSystem/ButtonR2";
    image "buttons/stick-l3": "textures/ui/Controls/DefaultController/ButtonL3",
        "textures/ui/Controls/PlayStationController/ButtonL3",
        "textures/ui/Controls/DesignSystem/ButtonL3";
    image "buttons/stick-r3": "textures/ui/Controls/DefaultController/ButtonR3",
        "textures/ui/Controls/PlayStationController/ButtonR3",
        "textures/ui/Controls/DesignSystem/ButtonR3";
    image "buttons/stick-l": "textures/ui/Controls/DefaultController/Thumbstick1",
        "textures/ui/Controls/XboxController/Thumbstick1",
        "textures/ui/Controls/PlayStationController/Thumbstick1",
        "textures/ui/Controls/DesignSystem/Thumbstick1";
    image "buttons/stick-r": "textures/ui/Controls/DefaultController/Thumbstick2",
        "textures/ui/Controls/XboxController/Thumbstick2",
        "textures/ui/Controls/PlayStationController/Thumbstick2",
        "textures/ui/Controls/DesignSystem/Thumbstick2";
    image "buttons/stick-l-ways": "textures/ui/Controls/xboxLSDirectional",
        "textures/ui/Controls/DesignSystem/Thumbstick1Directional";
    image "buttons/stick-r-ways": "textures/ui/Controls/xboxRSDirectional",
        "textures/ui/Controls/DesignSystem/Thumbstick2Directional";
    image "buttons/start": "textures/ui/Controls/xboxmenu",
        "textures/ui/Controls/XboxController/ButtonStart",
        "textures/ui/Controls/DefaultController/ButtonStart",
        "textures/ui/Controls/DesignSystem/ButtonStart",
        "textures/ui/Controls/PlayStationController/PS4/ButtonOptions",
        "textures/ui/Controls/PlayStationController/PS5/ButtonOptions";
    image "buttons/select": "textures/ui/Controls/xboxView",
        "textures/ui/Controls/XboxController/ButtonSelect",
        "textures/ui/Controls/DefaultController/ButtonSelect",
        "textures/ui/Controls/DesignSystem/ButtonSelect";
    image "buttons/share": "textures/ui/Controls/PlayStationController/PS4/ButtonShare",
        "textures/ui/Controls/PlayStationController/PS5/ButtonShare";
    image "buttons/touchpad": "textures/ui/Controls/PlayStationController/PS4/ButtonTouchpad",
        "textures/ui/Controls/PlayStationController/PS5/ButtonTouchpad";
    image "buttons/shape-cross": "textures/ui/Controls/PlayStationController/ButtonCross";
    image "buttons/shape-circle": "textures/ui/Controls/PlayStationController/ButtonCircle";
    image "buttons/shape-square": "textures/ui/Controls/PlayStationController/ButtonSquare";
    image "buttons/shape-triangle": "textures/ui/Controls/PlayStationController/ButtonTriangle";
    image "buttons/pad-up": "textures/ui/Controls/dpadUp",
        "textures/ui/Controls/XboxController/DPadUp", "textures/ui/Controls/DefaultController/DPadUp",
        "textures/ui/Controls/PlayStationController/DPadUp",
        "textures/ui/Controls/DesignSystem/DpadUp";
    image "buttons/pad-down": "textures/ui/Controls/dpadDown",
        "textures/ui/Controls/XboxController/DPadDown",
        "textures/ui/Controls/DefaultController/DPadDown",
        "textures/ui/Controls/PlayStationController/DPadDown",
        "textures/ui/Controls/DesignSystem/DpadDown";
    image "buttons/pad-left": "textures/ui/Controls/dpadLeft",
        "textures/ui/Controls/XboxController/DPadLeft",
        "textures/ui/Controls/DefaultController/DPadLeft",
        "textures/ui/Controls/PlayStationController/DPadLeft",
        "textures/ui/Controls/DesignSystem/DpadLeft";
    image "buttons/pad-right": "textures/ui/Controls/dpadRight",
        "textures/ui/Controls/XboxController/DPadRight",
        "textures/ui/Controls/DefaultController/DPadRight",
        "textures/ui/Controls/PlayStationController/DPadRight",
        "textures/ui/Controls/DesignSystem/DpadRight";

    // Keys.
    image "buttons/key": "textures/ui/Controls/key_single",
        "textures/ui/Controls/InputActionLabelPlaceholder";
    image "buttons/key-apostrophe": "textures/ui/Controls/apostrophe";
    image "buttons/key-backspace": "textures/ui/Controls/backspace";
    image "buttons/key-comma": "textures/ui/Controls/comma";
    image "buttons/key-command": "textures/ui/Controls/command";
    image "buttons/key-grave": "textures/ui/Controls/graveaccent";
    image "buttons/key-option": "textures/ui/Controls/option";
    image "buttons/key-period": "textures/ui/Controls/period";
    image "buttons/key-return": "textures/ui/Controls/return";
    image "buttons/key-shift": "textures/ui/Controls/shift";
    image "buttons/key-space": "textures/ui/Controls/spacebar";
    image "buttons/key-tab": "textures/ui/Controls/tab";

    // Controls for a finger.
    image "buttons/touch-jump": "textures/ui/Input/JumpButtonRegular";
    image "buttons/touch-jump-pressed": "textures/ui/Input/JumpButtonPressed";
    image "buttons/touch-crouch": "textures/ui/Input/CrouchButtonRegular";
    image "buttons/touch-crouch-pressed": "textures/ui/Input/CrouchButtonPressed";
    image "buttons/touch-sprint": "textures/ui/Input/SprintButtonRegular";
    image "buttons/touch-sprint-pressed": "textures/ui/Input/SprintButtonPressed";
    image "buttons/touch-strafe": "textures/ui/Input/StrafeButtonRegular";
    image "buttons/touch-strafe-pressed": "textures/ui/Input/StrafeButtonPressed";
    image "buttons/touch-aim": "textures/ui/Input/AimStrafeButtonRegular";
    image "buttons/touch-aim-pressed": "textures/ui/Input/AimStrafeButtonPressed";

    // Plain shapes and light.
    image "shapes/clear": "textures/Blank";
    image "shapes/square-white": "textures/SelfView/whiteRect", "textures/ui/InGameMenu/WhiteSquare",
        "textures/ui/Settings/Slider/BarLeft", "textures/ui/Settings/Slider/BarRight",
        "textures/ui/InspectMenu/scroll_bar", "textures/ui/scrollbar", "textures/ui/scroll-top",
        "textures/ui/scroll-middle", "textures/ui/scroll-bottom", "textures/ui/InGameMenu/ScrollTop",
        "textures/ui/InGameMenu/ScrollMiddle", "textures/ui/InGameMenu/ScrollBottom",
        "textures/StudioSharedUI/ScrollBarTop", "textures/StudioSharedUI/ScrollBarMiddle",
        "textures/StudioSharedUI/ScrollBarBottom", "textures/ui/TopBar/HealthBar",
        "textures/ui/TopBar/HealthBarTV", "textures/ui/Vehicle/SpeedBar";
    image "shapes/square-black": "textures/blackBkg_square";
    image "shapes/square-green": "textures/ui/LegacyRbxGui/health_greenBar";
    image "shapes/square-dark": "textures/ui/newBkg_square", "textures/ui/LoadingBKG",
        "textures/ui/LoadingScreen/BackgroundDark", "textures/ui/PurchasePrompt/LoadingBG",
        "textures/ui/PlayerList/CharacterImageBackground", "textures/ui/TopBar/HealthBarBase",
        "textures/ui/TopBar/HealthBarBaseTV", "textures/ui/Vehicle/SpeedBarBKG",
        "textures/ui/Vehicle/SpeedBarEmpty", "textures/ui/Health-BKG-Center",
        "textures/ui/Health-BKG-Left-Cap", "textures/ui/Health-BKG-Right-Cap",
        "textures/ui/Slider-BKG-Center", "textures/ui/Slider-BKG-Left-Cap",
        "textures/ui/Slider-BKG-Right-Cap";
    image "shapes/circle-white": "textures/whiteCircle", "textures/ui/VR/circleWhite",
        "textures/ui/TopBar/Round", "textures/ui/Input/Disk_padded",
        "textures/ui/Controls/RadialFill";
    image "shapes/circle-black": "textures/blackBkg_round";
    image "shapes/circle-dark": "textures/ui/Emotes/Large/CircleBackground",
        "textures/ui/Emotes/Small/CircleBackground", "textures/ui/Emotes/TenFoot/CircleBackground",
        "textures/ui/TopBar/iconBase", "textures/ui/PlayerList/AvatarBackground",
        "textures/ui/PlayerList/NewAvatarBackground",
        "textures/ui/Keyboard/close_button_background";
    image "shapes/circle-outline": "textures/ui/Input/Ring_padded",
        "textures/ui/Keyboard/close_button_selection", "textures/ui/VR/recenterFrame";
    image "shapes/circle-cutout": "textures/ui/InGameMenu/CircleCutout";
    image "shapes/quarter-circle": "textures/ui/InGameMenu/QuarterCircle";
    image "shapes/gradient": "textures/gradient";
    image "shapes/shadow": "textures/shadowblurmask", "textures/ui/TopBar/dropshadow",
        "textures/StudioSharedUI/dropShadow", "textures/ui/PlayerList/TileShadowMissingTop";
    image "shapes/vignette": "textures/loading/loadingvignette", "textures/ui/VR/edgeBlur";
    image "shapes/vignette-red": "textures/ui/TopBar/HurtOverlayAsset";
    image "shapes/shimmer": "textures/ui/ErrorPrompt/ShimmerOverlay";
    image "shapes/line-dashed": "textures/ui/Input/DashedLine";
    image "shapes/line-dashed-upright": "textures/ui/Input/DashedLine90";
    image "shapes/grid-2": "textures/grid2";
    image "shapes/grid-4": "textures/grid4";
    image "shapes/grid-16": "textures/grid16";
    image "shapes/checks": "textures/meshPartFallback";
    image "shapes/stripes": "textures/loading/loadingTexture", "textures/loading/darkLoadingTexture";
    image "shapes/image-placeholder": "textures/ui/GuiImagePlaceholder",
        "textures/StudioConvertToPackagePlugin/placeholder",
        "textures/StudioSharedUI/TransparentWhiteImagePlaceholder";

    // Panels and buttons to be cut into nine. Each is 32 pixels a side with corners of 8.
    image "shapes/panel-white": "textures/ui/RoundedRect8px", "textures/ui/btn_white",
        "textures/ui/btn_newWhite", "textures/ui/btn_newWhiteGlow",
        "textures/ui/InspectMenu/Button_white", "textures/ui/ErrorPrompt/PrimaryButton",
        "textures/ui/PerformanceStats/BackgroundRounded", "textures/ui/VR/rectBackgroundWhite",
        "textures/ui/Menu/rectBackgroundWhite", "textures/StudioSharedUI/RoundedCenterBackground",
        "textures/ui/Lobby/Buttons/nine_slice_button",
        "textures/ui/Lobby/Buttons/more_nine_slice_button";
    image "shapes/panel-outline": "textures/ui/InspectMenu/Button_outline",
        "textures/ui/ErrorPrompt/SecondaryButton", "textures/StudioSharedUI/RoundedCenterBorder";
    image "shapes/panel-dark": "textures/ui/Modal", "textures/ui/Menu/buttonBackground",
        "textures/ui/Menu/rectBackground", "textures/ui/VR/buttonBackground",
        "textures/ui/VR/rectBackground", "textures/ui/VR/button", "textures/ui/btn_greyTransp",
        "textures/ui/Settings/MenuBarAssets/MenuBackground",
        "textures/ui/Settings/MenuBarAssets/MenuButton", "textures/ui/Chat/VRChatBackground",
        "textures/ui/Camera/CameraToast9Slice", "textures/ui/PurchasePrompt/PurchasePromptBG";
    image "shapes/panel-grey": "textures/ui/btn_grey", "textures/ui/btn_newGrey",
        "textures/ui/btn_newGreyGlow", "textures/ui/SingleButton", "textures/ui/SingleButtonDown",
        "textures/ui/ButtonLeft", "textures/ui/ButtonLeftDown", "textures/ui/ButtonRight",
        "textures/ui/ButtonRightDown", "textures/ui/Menu/buttonHover", "textures/ui/VR/buttonHover",
        "textures/ui/PurchasePrompt/LeftButton", "textures/ui/PurchasePrompt/LeftButtonDown",
        "textures/ui/PurchasePrompt/RightButton", "textures/ui/PurchasePrompt/RightButtonDown",
        "textures/ui/PurchasePrompt/SingleButton", "textures/ui/PurchasePrompt/SingleButtonDown",
        "textures/ui/Settings/LeaveGame/Button_1080";
    image "shapes/panel-blue": "textures/ui/btn_newBlue", "textures/ui/btn_newBlueGlow",
        "textures/ui/Menu/buttonActive", "textures/ui/VR/buttonActive",
        "textures/ui/VR/buttonSelected", "textures/ui/Settings/MenuBarAssets/MenuButtonSelected",
        "textures/ui/Slider-Fill-Center", "textures/ui/Slider-Fill-Left-Cap",
        "textures/ui/Slider-Fill-Right-Cap", "textures/ui/Settings/Slider/SelectedBarLeft",
        "textures/ui/Settings/Slider/SelectedBarRight";
    image "shapes/panel-red": "textures/ui/btn_red", "textures/ui/btn_redGlow",
        "textures/ui/Chat/MessageCounter";
    image "shapes/panel-orange": "textures/ui/Emotes/Editor/Large/OrangeHighlight",
        "textures/ui/Emotes/Editor/Small/OrangeHighlight",
        "textures/ui/Emotes/Editor/TenFoot/OrangeHighlight";
    image "shapes/panel-top": "textures/ui/TopRoundedRect8px";
    image "shapes/panel-bottom": "textures/ui/BottomRoundedRect8px";
    image "shapes/panel-left": "textures/StudioSharedUI/RoundedLeftBackground",
        "textures/AvatarToolsShared/RoundedBackgroundLeft";
    image "shapes/panel-right": "textures/StudioSharedUI/RoundedRightBackground",
        "textures/AvatarToolsShared/RoundedBackgroundRight";
    image "shapes/selection": "textures/ui/SelectionBox", "textures/ui/InspectMenu/selection_regular",
        "textures/ui/InspectMenu/selection_rounded", "textures/ui/InspectMenu/gr-item-selector",
        "textures/ui/Keyboard/key_selection_9slice",
        "textures/ui/Settings/MenuBarAssets/MenuSelection",
        "textures/ui/Settings/LeaveGame/gr-item selector-8px corner",
        "textures/ui/Lobby/Buttons/glow_nine_slice";
    image "shapes/bubble-white": "textures/ui/dialog_white", "textures/ui/chatBubble_white_notify_bkg";
    image "shapes/bubble-blue": "textures/ui/dialog_blue", "textures/ui/chatBubble_blue_notify_bkg";
    image "shapes/bubble-green": "textures/ui/dialog_green",
        "textures/ui/chatBubble_green_notify_bkg";
    image "shapes/bubble-red": "textures/ui/dialog_red", "textures/ui/chatBubble_red_notify_bkg";
    image "shapes/bubble-tail": "textures/ui/dialog_tail";

    // Materials an interface shows, as the terrain's own colours.
    engine "terrain/asphalt": "textures/ui/LegacyRbxGui/Asphalt";
    engine "terrain/brick": "textures/ui/LegacyRbxGui/brickSide";
    engine "terrain/concrete": "textures/ui/LegacyRbxGui/Cement";
    engine "terrain/cobblestone": "textures/ui/LegacyRbxGui/StoneBlockSide";
    engine "terrain/sand": "textures/ui/LegacyRbxGui/sandside";
    engine "terrain/ground": "textures/ui/LegacyRbxGui/GravelSide";
    engine "terrain/woodplanks": "textures/ui/LegacyRbxGui/PlankSide";
}
