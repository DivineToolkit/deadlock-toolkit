use std::fmt;

/// A block kind: four ASCII bytes, as stored in the block table.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FourCC(pub [u8; 4]);

impl FourCC {
    pub const AGRP: Self = Self(*b"AGRP");
    pub const ANIM: Self = Self(*b"ANIM");
    pub const ASEQ: Self = Self(*b"ASEQ");
    pub const CTRL: Self = Self(*b"CTRL");
    pub const DATA: Self = Self(*b"DATA");
    pub const DSTF: Self = Self(*b"DSTF");
    pub const FLCI: Self = Self(*b"FLCI");
    pub const INSG: Self = Self(*b"INSG");
    pub const LACO: Self = Self(*b"LaCo");
    pub const MBUF: Self = Self(*b"MBUF");
    pub const MDAT: Self = Self(*b"MDAT");
    pub const MIDX: Self = Self(*b"MIDX");
    pub const MRPH: Self = Self(*b"MRPH");
    pub const MVTX: Self = Self(*b"MVTX");
    pub const NTRO: Self = Self(*b"NTRO");
    pub const PHYS: Self = Self(*b"PHYS");
    pub const RED2: Self = Self(*b"RED2");
    pub const REDI: Self = Self(*b"REDI");
    pub const RERL: Self = Self(*b"RERL");
    pub const SNAP: Self = Self(*b"SNAP");
    pub const SRMA: Self = Self(*b"SrMa");
    pub const STAT: Self = Self(*b"STAT");
    pub const TBUF: Self = Self(*b"TBUF");
    pub const VBIB: Self = Self(*b"VBIB");

    /// The boundary Valve's compiler starts a block of this kind on.
    pub(crate) fn alignment(self) -> usize {
        match self {
            Self::RERL => 4,
            Self::REDI => 8,
            _ => 16,
        }
    }
}

impl fmt::Display for FourCC {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for &b in &self.0 {
            if b.is_ascii_graphic() {
                write!(f, "{}", char::from(b))?;
            } else {
                write!(f, "\\x{b:02x}")?;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for FourCC {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FourCC({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::FourCC;

    #[test]
    fn prints_as_text() {
        assert_eq!(FourCC::SRMA.to_string(), "SrMa");
        assert_eq!(FourCC::VBIB.to_string() + &FourCC::NTRO.to_string(), "VBIBNTRO");
        assert_eq!(format!("{:?}", FourCC(*b"A\0\x7fB")), "FourCC(A\\x00\\x7fB)");
    }

    #[test]
    fn alignment_follows_valve() {
        assert_eq!((FourCC::RERL.alignment(), FourCC::REDI.alignment(), FourCC::DATA.alignment(), FourCC(*b"NEW!").alignment()), (4, 8, 16, 16));
    }
}
