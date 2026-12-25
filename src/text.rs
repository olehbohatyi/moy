//! The phrases that are always the same. Each has 19 characters, like a line of
//! the help. What has a name or a path in it is where it is used, and short.

macro_rules! phrases {
    ($($name:ident = $text:literal;)*) => {
        $(pub const $name: &str = $text;)*
        #[cfg(test)]
        const ALL: &[&str] = &[$($text),*];
    };
}

phrases! {
    // Questions.
    CONFIG_USUAL = "config ~/.dotfiles?";
    ATTACH_ALL = "attach all of them?";
    DETACH_ALL = "detach all and moy?";
    DETACH_REST = "detach all but moy?";
    FILES_SAFE = "your files are safe";
    START_ANEW = "moy will start anew";
    TYPE_LETTER = "type a letter above";
    // What to do next.
    START = "start: moy c [path]";
    DETACH_FIRST = "first detach: moy d";
    ADD = "moy a [name] [path]";
    SEE_HELP = "run moy to see help";
    PART = "choose a part of it";
    FILE_OF = "choose a file of it";
    // How it is.
    NO_CHANGE = "nothing changed yet";
    NO_CONFIG = "no config found yet";
    NO_USUAL = "missing ~/.dotfiles";
    NO_PACKAGE = "there is no package";
    NO_LINKS = "nothing to link now";
    NO_ATTACHED = "nothing is attached";
    NOT_OURS = "moy did not link it";
    // What is wrong.
    TOO_MANY = "too many words here";
    NOT_UTF8 = "name is not in utf8";
    NO_HOME = "HOME is not correct";
    NO_UNDO = "could not undo this";
    CHANGED = "it has just changed";
    NO_FOLDER = "a folder is missing";
    DOTS_INSIDE = "dotfiles are inside";
    ONLY_FILES = "only files are used";
    NO_FILE = "file or folder only";
    RULES = "rules are no config";
    // The answer diff.
    EQUAL = "the files are equal";
    RIGHTS = "only rights changed";
    NO_TEXT = "these are not texts";
    TOO_LONG = "too long to compare";
    NO_BREAK = "no line break after";
    // In moy.toml.
    BELOW_SKIP = "put it below [skip]";
    ONE_SKIP = "expected one [skip]";
    A_SYSTEM = "use macos, or linux";
    A_NAME = "like macos = [\"i3\"]";
    A_LIST = "expected [\"a\", \"b\"]";
    TWICE = "it is already there";
    NO_END = "the list has no end";
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_phrase_has_19_characters() {
        for text in super::ALL {
            assert_eq!(text.chars().count(), 19, "{text}");
        }
    }
}
