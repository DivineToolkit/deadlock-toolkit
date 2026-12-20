//! The text of vector images and scripts.
//!
//! A vector image's DATA is the CRC-32 of the SVG, an empty table and the SVG text; `panorama.dll` hands the text
//! with its length to an XML parser (`sub_180132170`, no NUL needed) and on failure logs `Unable to parse SVG` and
//! fails the load (the game ships one such file, `control_icons/mouse1.vsvg_c`, which holds a PNG). What the SVG
//! renderer draws of the parsed document is not traced. A script's DATA is its JavaScript text alone; the engine
//! refuses a script path with `..` in it.

use crate::{Data, Error, File, Kind, Result};

impl Data {
    /// A vector image's DATA for this SVG: the lead is the CRC-32 of the text, the table empty.
    pub fn vector_image(svg: impl Into<Vec<u8>>, resource_version: u16) -> Self {
        let mut d = Data::new(Kind::VectorImage, resource_version);
        d.set_body(svg);
        d
    }
}

impl File<'_> {
    fn want(&self, kind: Kind) -> Result<()> {
        if self.kind() == kind {
            Ok(())
        } else {
            Err(Error::WrongKind { want: kind, got: self.kind() })
        }
    }

    /// A vector image's SVG text.
    pub fn svg(&self) -> Result<&str> {
        self.want(Kind::VectorImage)?;
        self.data.text()
    }

    /// Replaces a vector image's SVG; the lead CRC follows on write.
    pub fn set_svg(&mut self, svg: &str) -> Result<()> {
        self.want(Kind::VectorImage)?;
        self.data.set_body(svg);
        Ok(())
    }

    /// A script's JavaScript text.
    pub fn script(&self) -> Result<&str> {
        self.want(Kind::Script)?;
        self.data.text()
    }

    /// Replaces a script's text; DATA is the text alone.
    pub fn set_script(&mut self, script: &str) -> Result<()> {
        self.want(Kind::Script)?;
        self.data.set_body(script);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::container;
    use s2_resource::FourCC;

    #[test]
    fn svg_and_script_text() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>";
        let d = Data::vector_image(svg, 2);
        let bytes = container(2, &[(FourCC::RED2, vec![0; 16]), (FourCC::DATA, d.to_bytes())]);
        assert_eq!(&d.to_bytes()[..6], [crc32fast::hash(svg.as_bytes()).to_le_bytes().as_slice(), &[0, 0]].concat());
        let mut f = File::parse(&bytes, Kind::VectorImage).unwrap();
        assert_eq!(f.svg().unwrap(), svg);
        assert!(matches!(f.script(), Err(Error::WrongKind { .. })));
        f.set_svg("<svg/>").unwrap();
        let out = f.to_bytes().unwrap();
        let back = File::parse(&out, Kind::VectorImage).unwrap();
        assert_eq!((back.svg().unwrap(), back.data().stored_lead()), ("<svg/>", crc32fast::hash(b"<svg/>")));

        let js = b"\"use strict\";".to_vec();
        let bytes = container(2, &[(FourCC::RED2, vec![0; 16]), (FourCC::DATA, js.clone())]);
        let mut f = File::parse(&bytes, Kind::Script).unwrap();
        assert_eq!(f.script().unwrap(), "\"use strict\";");
        f.set_script("x();").unwrap();
        assert_eq!(File::parse(&f.to_bytes().unwrap(), Kind::Script).unwrap().data().body(), b"x();");
        assert!(f.set_svg("<svg/>").is_err());
    }
}
