use std::fmt;

/// `BuilderMode` is a bitmask of options for diagnostics and checking.
///
/// Mirrors go/ssa's `BuilderMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BuilderMode(u32);

impl BuilderMode {
    /// Print package inventory to stdout. (Go: `PrintPackages`)
    pub const PRINT_PACKAGES: Self = Self(1 << 0);
    /// Print function SSA code to stdout. (Go: `PrintFunctions`)
    pub const PRINT_FUNCTIONS: Self = Self(1 << 1);
    /// Log source locations as SSA builder progresses. (Go: `LogSource`)
    pub const LOG_SOURCE: Self = Self(1 << 2);
    /// Perform sanity checking of function bodies. (Go: `SanityCheckFunctions`)
    pub const SANITY_CHECK_FUNCTIONS: Self = Self(1 << 3);
    /// Build naïve SSA form: don't replace local loads/stores with registers.
    /// (Go: `NaiveForm`)
    pub const NAIVE_FORM: Self = Self(1 << 4);
    /// Build packages serially, not in parallel. (Go: `BuildSerially`)
    pub const BUILD_SERIALLY: Self = Self(1 << 5);
    /// Enable debug info for all packages. (Go: `GlobalDebug`)
    pub const GLOBAL_DEBUG: Self = Self(1 << 6);
    /// Build init functions without guards or calls to dependent inits.
    /// (Go: `BareInits`)
    pub const BARE_INITS: Self = Self(1 << 7);
    /// Instantiate generics functions (monomorphize) while building.
    /// (Go: `InstantiateGenerics`)
    pub const INSTANTIATE_GENERICS: Self = Self(1 << 8);
    /// guff-only, not in go/ssa: initialize a *partial* array literal in
    /// place when it is assigned to a plain address, as honnef's IR (go/ir
    /// v0.8.2 `builder.assign`) does — staticcheck's view of the code. x/tools
    /// v0.52's go/ssa always copies; builds for go/ssa-based linters
    /// (wastedassign, gosec, …) leave this off. Set by `buildir`. Has no
    /// letter in [`BuilderMode::set`].
    pub const IR_IN_PLACE_PARTIAL_ARRAYS: Self = Self(1 << 9);
    /// guff-only, not in go/ssa: buffer the stores a composite literal makes
    /// into its own storage and emit them after every element has been
    /// evaluated, as x/tools v0.50's go/ssa did and as honnef's IR (go/ir
    /// v0.8.2) effectively does by building one `CompositeValue` and storing
    /// it once. x/tools v0.52's `compLit` stores each field/element as soon
    /// as it is evaluated, and records an extra DebugRef for the value of an
    /// implied `&T{…}` (`[]*T{{}}`); builds for go/ssa-based linters leave
    /// this off. Implied by [`BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS`],
    /// whose in-place fill needs the buffer. Set by `buildir`. Has no letter
    /// in [`BuilderMode::set`].
    pub const IR_COMPLIT_STOREBUF: Self = Self(1 << 10);
    /// guff-only, not in go/ssa: compute the index mode of a type-parameter
    /// operand as honnef's IR (go/ir v0.8.2 `indexType`) does, folding the
    /// terms' modes with a `meet` that returns the maximum
    /// ([`index_type_meet_max`](crate::typeset::index_type_meet_max)).
    /// x/tools v0.53's go/ssa takes the minimum: `x[i]` for `T ~string |
    /// ~[]byte` is an `Index` there and an `IndexAddr` + load in go/ir, and
    /// for `T ~[2]byte | ~[]byte` go/ssa copies `x` into a local first.
    /// Builds for go/ssa-based linters leave this off. Set by `buildir`. Has
    /// no letter in [`BuilderMode::set`].
    pub const IR_INDEX_MEET_MAX: Self = Self(1 << 11);
    /// guff-only, not in go/ssa: fold `len(x)`/`cap(x)` to a constant only
    /// when the core type of `x`'s dereferenced type is an array, as honnef's
    /// IR (go/ir v0.8.2 `builder.builtin`) and x/tools v0.52's go/ssa do.
    /// x/tools v0.53's go/ssa (`arrayLen`) folds whenever every term of the
    /// type set, pointers stripped, is an array of one length — also
    /// `T ~[N]E | ~*[N]E` and `T ~[N]E | ~[N]F`, which have no core type.
    /// Builds for go/ssa-based linters leave this off. Set by `buildir`. Has
    /// no letter in [`BuilderMode::set`].
    pub const IR_LEN_CORE_TYPE: Self = Self(1 << 12);
    /// guff-only, with [`BuilderMode::IR_IN_PLACE_PARTIAL_ARRAYS`]: keep
    /// go/ssa's body too for a function the two IRs assign a literal
    /// differently in ([`crate::function::LiftNotes::go_ssa_body`]). Set by
    /// `buildir` when an analyzer that reads it is enabled. Has no letter in
    /// [`BuilderMode::set`].
    pub const KEEP_GO_SSA_BODY: Self = Self(1 << 13);

    /// Returns `true` if `self` contains all of the flags in `other`.
    pub fn contains(&self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Set parses the flag characters in `s` and updates `self`.
    ///
    /// The string is a sequence of zero or more of these letters:
    /// - `C`: perform sanity checking of the SSA form.
    /// - `D`: include debug info for every function.
    /// - `P`: print package inventory.
    /// - `F`: print function SSA code.
    /// - `S`: log source locations as SSA builder progresses.
    /// - `L`: build distinct packages serially instead of in parallel.
    /// - `N`: build naive SSA form.
    /// - `I`: build bare init functions.
    /// - `G`: instantiate generic function bodies.
    ///
    /// (Go: `(*BuilderMode).Set`)
    pub fn set(&mut self, s: &str) -> Result<(), String> {
        let mut mode = 0;
        for c in s.chars() {
            match c {
                'D' => mode |= Self::GLOBAL_DEBUG.0,
                'P' => mode |= Self::PRINT_PACKAGES.0,
                'F' => mode |= Self::PRINT_FUNCTIONS.0,
                'S' => mode |= Self::LOG_SOURCE.0 | Self::BUILD_SERIALLY.0,
                'C' => mode |= Self::SANITY_CHECK_FUNCTIONS.0,
                'N' => mode |= Self::NAIVE_FORM.0,
                'L' => mode |= Self::BUILD_SERIALLY.0,
                'I' => mode |= Self::BARE_INITS.0,
                'G' => mode |= Self::INSTANTIATE_GENERICS.0,
                _ => return Err(format!("unknown BuilderMode option: {:?}", c)),
            }
        }
        self.0 = mode;
        Ok(())
    }
}

impl std::ops::BitOr for BuilderMode {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for BuilderMode {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl fmt::Display for BuilderMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Go's String() implementation order:
        if self.contains(Self::GLOBAL_DEBUG) {
            f.write_str("D")?;
        }
        if self.contains(Self::PRINT_PACKAGES) {
            f.write_str("P")?;
        }
        if self.contains(Self::PRINT_FUNCTIONS) {
            f.write_str("F")?;
        }
        if self.contains(Self::LOG_SOURCE) {
            f.write_str("S")?;
        }
        if self.contains(Self::SANITY_CHECK_FUNCTIONS) {
            f.write_str("C")?;
        }
        if self.contains(Self::NAIVE_FORM) {
            f.write_str("N")?;
        }
        if self.contains(Self::BUILD_SERIALLY) {
            f.write_str("L")?;
        }
        if self.contains(Self::BARE_INITS) {
            f.write_str("I")?;
        }
        if self.contains(Self::INSTANTIATE_GENERICS) {
            f.write_str("G")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_builder_mode_set_string() {
        let mut mode = BuilderMode::default();
        mode.set("CP").unwrap();
        assert_eq!(mode.to_string(), "PC");
        assert!(mode.contains(BuilderMode::SANITY_CHECK_FUNCTIONS));
        assert!(mode.contains(BuilderMode::PRINT_PACKAGES));
        assert!(!mode.contains(BuilderMode::PRINT_FUNCTIONS));

        mode.set("S").unwrap();
        // 'S' sets LogSource and BuildSerially. 
        // Display order: S comes before L.
        assert_eq!(mode.to_string(), "SL");
        assert!(mode.contains(BuilderMode::LOG_SOURCE));
        assert!(mode.contains(BuilderMode::BUILD_SERIALLY));

        mode.set("DPI").unwrap();
        assert_eq!(mode.to_string(), "DPI");

        assert!(mode.set("X").is_err());
    }

    #[test]
    fn test_builder_mode_bitor() {
        let mode = BuilderMode::PRINT_PACKAGES | BuilderMode::PRINT_FUNCTIONS;
        assert_eq!(mode.to_string(), "PF");
    }
}
