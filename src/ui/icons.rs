//! Every icon in the app, all from one family (Phosphor).
use egui_phosphor::regular as p;

pub const MIXER: &str = p::FADERS;
pub const MIC: &str = p::MICROPHONE;
pub const MIC_MUTED: &str = p::MICROPHONE_SLASH;
pub const SETTINGS: &str = p::GEAR_SIX;
pub const SOUND: &str = p::SPEAKER_HIGH;
pub const MUTED: &str = p::SPEAKER_X;
pub const OUTPUT: &str = p::HEADPHONES;
pub const SPARE: &str = p::DESKTOP;
pub const STREAM: &str = p::BROADCAST;
pub const CARD: &str = p::USB;
pub const SEND: &str = p::PLUGS;
pub const EFFECTS: &str = p::SLIDERS_HORIZONTAL;
pub const EQUALIZER: &str = p::EQUALIZER;
pub const CHATMIX: &str = p::SCALES;
pub const SPATIAL: &str = p::CUBE_FOCUS;
pub const DENOISE: &str = p::SPARKLE;
pub const REDUCE: &str = p::FAN;
pub const GATE: &str = p::DOOR_OPEN;
pub const COMPRESS: &str = p::WAVEFORM;
pub const SMART: &str = p::GAUGE;
pub const BOOST: &str = p::LIGHTNING;
pub const LOOKS: &str = p::PALETTE;
pub const LOG: &str = p::FILE_TEXT;
pub const FOLDER: &str = p::FOLDER_OPEN;
pub const STYLE: &str = p::SHAPES;
pub const ICONS: &str = p::SMILEY;
pub const BARS: &str = p::CHART_BAR;
pub const CHAT_APPS: &str = p::CHATS_CIRCLE;
pub const EAR: &str = p::EAR;
pub const KEYS: &str = p::KEYBOARD;
pub const PRESET: &str = p::BOOKMARK_SIMPLE;
pub const SHARE: &str = p::SHARE_NETWORK;
pub const COPY: &str = p::COPY_SIMPLE;
pub const UPDATE: &str = p::DOWNLOAD_SIMPLE;
pub const LOOK_AGAIN: &str = p::ARROWS_CLOCKWISE;
pub const SCREEN: &str = p::MONITOR;
pub const PLAY: &str = p::PLAY;
pub const REMOVE: &str = p::TRASH;
pub const EDIT: &str = p::PENCIL_SIMPLE;
pub const MORE: &str = p::DOTS_THREE_VERTICAL;
pub const ADD: &str = p::PLUS;
pub const CLOSE: &str = p::X;
pub const CHECK: &str = p::CHECK;
pub const DOWN: &str = p::CARET_DOWN;
pub const LEFT: &str = p::CARET_LEFT;
pub const RIGHT: &str = p::CARET_RIGHT;
pub const POWER: &str = p::POWER;
pub const WARN: &str = p::WARNING;
pub const INFO: &str = p::INFO;
pub const UNDO: &str = p::ARROW_COUNTER_CLOCKWISE;
pub const APP: &str = p::APP_WINDOW;
pub const DROP: &str = p::TRAY;
pub const LEFT_OUT: &str = p::PROHIBIT;
pub const SAVE: &str = p::FLOPPY_DISK;
pub const EXPORT: &str = p::EXPORT;
pub const PHONE: &str = p::DEVICE_MOBILE;
pub const GLOBE: &str = p::GLOBE;
/// The screen of a phone stays on, or turns off as usual.
pub const AWAKE: &str = p::SUN;
pub const ASLEEP: &str = p::MOON;
pub const DEVICES: &str = p::DEVICES;
pub const MOVE: &str = p::ARROWS_OUT_CARDINAL;
pub const RESIZE: &str = p::ARROW_DOWN_RIGHT;
pub const PASTE: &str = p::CLIPBOARD_TEXT;
pub const VOICE: &str = p::USER_SOUND;
pub const CHANGER: &str = p::MASK_HAPPY;
pub const LOOP: &str = p::REPEAT;
pub const QUALITY: &str = p::WAVE_SINE;
pub const DRAW: &str = p::PENCIL_LINE;
pub const SELECT: &str = p::SELECTION;
pub const BOARD: &str = p::GRID_NINE;
pub const STOP: &str = p::STOP;
pub const CUT: &str = p::SCISSORS;
pub const LEAVE: &str = p::DOTS_SIX_VERTICAL;

/// Offered for channels: the name saved in the settings, what it shows, and
/// the icon itself.
pub const CHOICES: [(&str, &str, &str); 80] = [
    ("game", "Game controller", p::GAME_CONTROLLER),
    ("chat", "Speech bubbles", p::CHATS_CIRCLE),
    ("music", "Music notes", p::MUSIC_NOTES),
    ("aux", "Squares", p::SQUARES_FOUR),
    ("wave", "Sound wave", p::WAVES),
    ("globe", "Globe", p::GLOBE),
    ("film", "Film", p::FILM_SLATE),
    ("tv", "Television", p::TELEVISION),
    ("play", "Play", p::PLAY_CIRCLE),
    ("vinyl", "Record", p::VINYL_RECORD),
    ("radio", "Radio", p::RADIO),
    ("guitar", "Guitar", p::GUITAR),
    ("headset", "Headset", p::HEADSET),
    ("speaker", "Loudspeaker", p::SPEAKER_HIFI),
    ("users", "People", p::USERS_THREE),
    ("phone", "Phone", p::PHONE),
    ("voice", "Voice", p::USER_SOUND),
    ("broadcast", "Broadcast", p::BROADCAST),
    ("bell", "Bell", p::BELL),
    ("desktop", "Computer", p::DESKTOP),
    ("app", "Window", p::APP_WINDOW),
    ("puzzle", "Puzzle piece", p::PUZZLE_PIECE),
    ("crosshair", "Crosshair", p::CROSSHAIR),
    ("sword", "Sword", p::SWORD),
    ("car", "Car", p::CAR_PROFILE),
    ("rocket", "Rocket", p::ROCKET),
    ("trophy", "Trophy", p::TROPHY),
    ("star", "Star", p::STAR),
    ("heart", "Heart", p::HEART),
    ("wind", "Wind", p::WIND),
    ("mic", "Microphone", p::MICROPHONE),
    ("stage", "Stage microphone", p::MICROPHONE_STAGE),
    ("headphones", "Headphones", p::HEADPHONES),
    ("home", "House", p::HOUSE),
    ("moon", "Moon", p::MOON),
    ("cat", "Cat", p::CAT),
    ("mask", "Mask", p::MASK_HAPPY),
    ("robot", "Robot", p::ROBOT),
    ("ghost", "Ghost", p::GHOST),
    ("alien", "Alien", p::ALIEN),
    ("skull", "Skull", p::SKULL),
    ("fire", "Fire", p::FIRE),
    ("megaphone", "Megaphone", p::MEGAPHONE),
    ("siren", "Siren", p::SIREN),
    ("ringing", "Ringing bell", p::BELL_RINGING),
    ("lightning", "Lightning", p::LIGHTNING),
    ("storm", "Thunderstorm", p::CLOUD_LIGHTNING),
    ("bomb", "Bomb", p::BOMB),
    ("confetti", "Confetti", p::CONFETTI),
    ("clap", "Applause", p::HANDS_CLAPPING),
    ("thumb", "Thumb up", p::THUMBS_UP),
    ("wave-hand", "Waving hand", p::HAND_WAVING),
    ("wink", "Winking face", p::SMILEY_WINK),
    ("sad", "Sad face", p::SMILEY_SAD),
    ("drama", "Sad mask", p::MASK_SAD),
    ("baby", "Baby", p::BABY),
    ("person", "Person", p::PERSON),
    ("detective", "Detective", p::DETECTIVE),
    ("crown", "Crown", p::CROWN),
    ("wand", "Magic wand", p::MAGIC_WAND),
    ("dog", "Dog", p::DOG),
    ("bird", "Bird", p::BIRD),
    ("rabbit", "Rabbit", p::RABBIT),
    ("cow", "Cow", p::COW),
    ("horse", "Horse", p::HORSE),
    ("bug", "Bug", p::BUG),
    ("fish", "Fish", p::FISH),
    ("mountains", "Mountains", p::MOUNTAINS),
    ("church", "Church", p::CHURCH),
    ("planet", "Planet", p::PLANET),
    ("piano", "Piano keys", p::PIANO_KEYS),
    ("metronome", "Metronome", p::METRONOME),
    ("tape", "Cassette", p::CASSETTE_TAPE),
    ("clock", "Clock", p::CLOCK),
    ("question", "Question mark", p::QUESTION),
    ("target", "Target", p::TARGET),
    ("dice", "Dice", p::DICE_FIVE),
    ("gift", "Gift", p::GIFT),
    ("eye", "Eye", p::EYE),
    ("knife", "Knife", p::KNIFE),
];

pub fn channel(key: &str) -> &'static str {
    CHOICES.iter().find(|c| c.0 == key).map_or(p::WAVES, |c| c.2)
}

#[cfg(test)]
pub fn all() -> impl Iterator<Item = &'static str> {
    [
        MIXER,
        PHONE,
        DEVICES,
        MOVE,
        RESIZE,
        MIC,
        MIC_MUTED,
        SETTINGS,
        SOUND,
        MUTED,
        OUTPUT,
        SPARE,
        STREAM,
        CARD,
        SEND,
        EFFECTS,
        EQUALIZER,
        CHATMIX,
        SPATIAL,
        DENOISE,
        REDUCE,
        GATE,
        COMPRESS,
        SMART,
        BOOST,
        LOOKS,
        LOG,
        FOLDER,
        STYLE,
        ICONS,
        BARS,
        CHAT_APPS,
        EAR,
        KEYS,
        PRESET,
        SHARE,
        COPY,
        REMOVE,
        EDIT,
        MORE,
        ADD,
        CLOSE,
        CHECK,
        DOWN,
        LEFT,
        RIGHT,
        POWER,
        WARN,
        INFO,
        UNDO,
        APP,
        DROP,
        LEFT_OUT,
        SAVE,
        PASTE,
        BOARD,
        STOP,
        CUT,
        PLAY,
        LOOP,
        CHANGER,
        VOICE,
    ]
    .into_iter()
    .chain(CHOICES.map(|c| c.2))
}
