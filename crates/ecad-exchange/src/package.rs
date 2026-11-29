//! Portable library packages (M9, section 5.1): Electric Studio's native exchange format.
//!
//! ```text
//! package.zip
//!   package.json      format, version, the library's id and name, manufacturers, and every
//!                     product with its revision object; the object list with SHA-256 and sizes
//!   objects/<sha256>  product revisions and all the assets they name
//! ```
//!
//! Reading is defensive: the archive is admitted ([`crate::zipsafe`]) with actual unpacked
//! sizes; the manifest must be the expected format; every entry must be `package.json` or a
//! listed `objects/<sha256>` exactly once; every object must match its hash and size; every
//! product's revision must be a product with the listed id; every asset a revision names must
//! be in the package (complete closure). Anything else is refused before any library write.
//! Hash integrity is not authentication: packages aren't signed yet.

use ecad_model::Part;
use ecad_model::product::{LibraryId, Manufacturer, is_sha256, revision_bytes, revision_from, sha256_hex};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

pub const FORMAT: &str = "electric-studio-package";
pub const VERSION: u32 = 1;
pub const MANIFEST: &str = "package.json";

pub const LIMITS: crate::zipsafe::Limits = crate::zipsafe::Limits {
    max_file: 512 << 20,
    max_entries: 50_000,
    max_entry: 64 << 20,
    max_total: 1 << 30,
    max_ratio: 250,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectEntry {
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductEntry {
    pub id: ecad_model::ProductId,
    pub revision: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    pub library: LibraryId,
    pub name: String,
    #[serde(default)]
    pub manufacturers: Vec<Manufacturer>,
    pub products: Vec<ProductEntry>,
    pub objects: Vec<ObjectEntry>,
}

/// A package read and verified.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub manifest: Manifest,
    /// Products with their revision names, in manifest order.
    pub products: Vec<(Part, String)>,
    /// Asset bytes by name.
    pub assets: BTreeMap<String, Vec<u8>>,
}

/// Write a package of `products` (current revisions) and the assets `asset` gives by name.
pub fn write(
    library: LibraryId,
    name: &str,
    manufacturers: &[Manufacturer],
    products: &[Part],
    asset: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let mut objects: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut entries = Vec::new();
    for p in products {
        let bytes = revision_bytes(p)?;
        let rev = sha256_hex(&bytes);
        entries.push(ProductEntry { id: p.id, revision: rev.clone() });
        objects.insert(rev, bytes);
        for a in &p.assets {
            let bytes = asset(&a.sha256)
                .ok_or_else(|| format!("{}: asset `{}` is missing from the library", p.label(), a.name))?;
            if sha256_hex(&bytes) != a.sha256 {
                return Err(format!("{}: asset `{}` is damaged", p.label(), a.name));
            }
            objects.insert(a.sha256.clone(), bytes);
        }
    }
    let used: BTreeSet<_> = products.iter().filter_map(|p| p.manufacturer_id).collect();
    let manifest = Manifest {
        format: FORMAT.into(),
        version: VERSION,
        library,
        name: name.into(),
        manufacturers: manufacturers.iter().filter(|m| used.contains(&m.id)).cloned().collect(),
        products: entries,
        objects: objects.iter().map(|(n, b)| ObjectEntry { sha256: n.clone(), size: b.len() as u64 }).collect(),
    };
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let json = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    w.start_file(MANIFEST, options).map_err(|e| e.to_string())?;
    w.write_all(&json).map_err(|e| e.to_string())?;
    for (n, bytes) in &objects {
        w.start_file(format!("objects/{n}"), options).map_err(|e| e.to_string())?;
        w.write_all(bytes).map_err(|e| e.to_string())?;
    }
    Ok(w.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Read and verify a package (see the module documentation). Nothing is written.
pub fn read(bytes: &[u8]) -> Result<Package, String> {
    let archive = crate::zipsafe::admit(bytes, &LIMITS)?;
    let manifest_bytes = archive.get(MANIFEST).ok_or("not a library package: no package.json")?;
    if crate::zipsafe::declares_dtd(manifest_bytes) {
        return Err("package.json declares a DTD".into());
    }
    let manifest: Manifest = serde_json::from_slice(manifest_bytes).map_err(|e| format!("package.json: {e}"))?;
    if manifest.format != FORMAT {
        return Err(format!("not a library package ({})", manifest.format));
    }
    if manifest.version > VERSION {
        return Err(format!("package version {} is newer than this program understands ({VERSION})", manifest.version));
    }
    let listed: BTreeMap<&str, u64> = manifest.objects.iter().map(|o| (o.sha256.as_str(), o.size)).collect();
    if listed.len() != manifest.objects.len() {
        return Err("package.json lists an object twice".into());
    }
    let mut objects: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (name, data) in &archive.entries {
        if name == MANIFEST {
            continue;
        }
        let Some(hash) = name.strip_prefix("objects/").filter(|h| is_sha256(h)) else {
            return Err(format!("`{name}`: not part of a library package"));
        };
        let Some(size) = listed.get(hash) else { return Err(format!("`{name}` isn't listed in package.json")) };
        if data.len() as u64 != *size || sha256_hex(data) != hash {
            return Err(format!("`{name}` doesn't match its listed hash and size"));
        }
        objects.insert(hash.to_owned(), data.clone());
    }
    if let Some(o) = manifest.objects.iter().find(|o| !objects.contains_key(&o.sha256)) {
        return Err(format!("object {} listed but missing", &o.sha256[..12.min(o.sha256.len())]));
    }
    let mut ids = BTreeSet::new();
    let makers: BTreeSet<_> = manifest.manufacturers.iter().map(|m| m.id).collect();
    if makers.len() != manifest.manufacturers.len() {
        return Err("a manufacturer is listed twice".into());
    }
    let mut products = Vec::new();
    let mut revisions = BTreeSet::new();
    for e in &manifest.products {
        if !ids.insert(e.id) {
            return Err(format!("product {} is listed twice", e.id.0));
        }
        let bytes = objects.get(&e.revision).ok_or_else(|| format!("product {}: its revision is missing", e.id.0))?;
        let part = revision_from(bytes)?;
        if part.id != e.id {
            return Err(format!("product {}: its revision is of another product", e.id.0));
        }
        if part.pin.is_some() {
            return Err(format!("{}: a package revision can't carry a project pin", part.label()));
        }
        if let Some(m) = part.manufacturer_id
            && !makers.contains(&m)
        {
            return Err(format!("{}: its manufacturer isn't in the package", part.label()));
        }
        for a in &part.assets {
            if !objects.contains_key(&a.sha256) {
                return Err(format!("{}: asset `{}` is missing from the package", part.label(), a.name));
            }
        }
        revisions.insert(e.revision.clone());
        products.push((part, e.revision.clone()));
    }
    let assets = objects.into_iter().filter(|(n, _)| !revisions.contains(n)).collect();
    Ok(Package { manifest, products, assets })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zipsafe::tests::zip_of;
    use ecad_model::product::{Asset, ProductKind};

    fn sample() -> (Vec<Part>, Vec<u8>) {
        let sheet = b"%PDF data sheet".to_vec();
        let mut p = Part::fresh(ProductKind::Commercial, "EX-1");
        p.assets.push(Asset {
            role: "datasheet".into(),
            name: "ex1.pdf".into(),
            sha256: sha256_hex(&sheet),
            size: sheet.len() as u64,
        });
        (vec![p, Part::fresh(ProductKind::Generic, "")], sheet)
    }

    #[test]
    fn a_package_round_trips_with_its_assets() {
        let (products, sheet) = sample();
        let bytes =
            write(LibraryId::new(), "Company", &[], &products, &|n| (n == sha256_hex(&sheet)).then(|| sheet.clone()))
                .unwrap();
        let pkg = read(&bytes).unwrap();
        assert_eq!(pkg.products.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), products);
        assert_eq!(pkg.assets.values().next().unwrap(), &sheet);
        // An asset the library doesn't have: refused at writing.
        assert!(write(LibraryId::new(), "C", &[], &products, &|_| None).is_err());
    }

    #[test]
    fn hostile_packages_are_refused() {
        let (products, sheet) = sample();
        let good = write(LibraryId::new(), "C", &[], &products, &|_| Some(sheet.clone())).unwrap();
        let pkg = read(&good).unwrap();
        let manifest = serde_json::to_vec(&pkg.manifest).unwrap();
        let rev = &pkg.manifest.products[0].revision;
        let rev_bytes = revision_bytes(&pkg.products[0].0).unwrap();
        // Missing asset (incomplete closure).
        let no_asset = zip_of(&[(MANIFEST, &manifest), (&format!("objects/{rev}"), &rev_bytes)], false);
        assert!(read(&no_asset).is_err());
        // Traversal, an unlisted entry, a tampered object.
        assert!(read(&zip_of(&[(MANIFEST, &manifest), ("../evil", b"x")], false)).is_err());
        assert!(read(&zip_of(&[(MANIFEST, &manifest), ("notes.txt", b"x")], false)).unwrap_err().contains("not part"));
        let tampered = zip_of(&[(MANIFEST, &manifest), (&format!("objects/{rev}"), b"tampered")], false);
        assert!(read(&tampered).unwrap_err().contains("hash"));
        assert!(read(&zip_of(&[("package.json", b"{\"format\":\"other\"}")], false)).is_err());
        let bomb = vec![0u8; 80 << 20];
        assert!(read(&zip_of(&[(MANIFEST, &manifest), ("objects/x", &bomb)], true)).is_err());
    }
}
