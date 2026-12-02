# Manufacturer data milestone review

MD1 and MD2 extend the M9 component library. MD3 evaluates real manufacturer files
on the isolated `md1-manufacturer-data` branch, based on accepted M16
`17917b8613ebe0bd283d9b72e5b3f2bb59f46f09`. [Tracking issue #63](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/63)

See the [manufacturer import guide](MANUFACTURER_IMPORT.md) for user workflows, the format
matrix and the ETIM mapping table. The shared model change is limited to the transient
`Parsed` contract and M9 planning. Existing library and project files use their current
formats. Source data uses the existing unknown `Spec` representation. Authoritative
geometry, engineering safety classification, terminal patterns, assets and relations follow
their existing authoring workflows. CAD geometry integration remains deferred until C2.

## Requirements and test evidence

| Acceptance criterion | Evidence |
|---|---|
| 1. Both formats use M9 | `supported_formats_keep_exact_identities_and_map_only_established_values` and the contained acceptance test `formats_share_exact_identity_revisions_and_verified_field_conflicts`. The real CLI applies both in `cli_conditionally_applies_both_manufacturer_formats_and_persists_reports` |
| 2. Exact order numbers | Both fixtures use a string `00017`. Acceptance verifies the exact number through desktop and cross-format matching |
| 3. Manufacturer and supplier separation | Both fixtures use independent maker, supplier and article identities. Reused supplier codes and legacy aliases cannot capture an existing product |
| 4. Units and provenance | Typed quantities compared by unit in parser tests. Acceptance checks the value and unverified imported field after commit |
| 5. Unmapped data | Fixtures include a frequency range, dimensions with different meanings, multilingual text, product and trade GTINs, packaging and unknown requirements. Parser tests assert source values and preview statistics survive |
| 6. Version refusal | `document_refusals_cover_versions_dtd_malformed_records_and_limits`: old XML/JSON versions, wrong namespace and delta transactions |
| 7. Identical reimport | Acceptance reapplies an unchanged import and asserts identical revision hash and empty product history |
| 8. Deterministic three-way conflict | Acceptance reproduces the same preview hash for identical state, input and decisions, and requires a field-level decision |
| 9. Verified values guarded | Acceptance verifies a rating without changing its value, then checks the importer opens a conflict. An explicit replacement invalidates the old verification. An absent typed field preserves the approved or existing value |
| 10. Relationships and matching | Fixture accessory and attachment references are retained with their source identifiers. Test asserts no active library asset or relationship and rejects ambiguous supplier trade IDs and maker numbers |
| 11. Pinned products and baselines | Acceptance takes the original revision through the registry, releases a baseline and reopens both working and released copies after a catalogue update. Existing M9 and S1 suites exercise refresh and lifecycle |
| 12. Compatibility and release gates | `desktop_preview_and_project_release_use_existing_engineering_gates` exercises the real desktop preview and release blocker. Existing M9 `f02_compatibility_needs_the_data_and_an_accepted_draft_never_releases` covers compatibility findings |
| 13. Hostile and oversized input | Parser tests exercise DTDs, malformed XML/JSON, duplicate JSON keys, excessive nested input and field lengths. Contained acceptance checks file-size refusal and cancellation. Existing M9 containment tests exercise Linux and Windows resource and access controls |
| 14. Interrupted commit | `cancelled_refused_and_interrupted_imports_cannot_publish` injects a durable-write fault, compares the reopened manifest, retries the reviewed plan and checks intact objects and report |
| 15. CSV and Excel | Existing M9 `library` acceptance suite and workbook worker tests |
| 16. Cumulative conveyor | Workspace acceptance suites including `conveyor`, `registry_conveyor`, `library`, `lifecycle` and `functional_modules` |
| 17. Linux and Windows | Same contained integration tests run in the hosted CI OS matrix. Results are reported at the exact published head |

## Security and bounds

The contained M9 worker accepts a byte stream, runs with the existing verified Linux
or Windows isolation and emits a bounded neutral reply. It has no catalogue path to
open. XML DTD and external entity resolution are disabled. Schema URLs, MIME roots,
attachments and other references remain inert. The importer accepts plain XML/JSON and
rejects ZIP input. CSV, workbook and portable package admission use their existing paths.

The file limit is 64 MiB, with up to 50,000 product rows, 48 levels of nesting, 5 million
input nodes and a 192 MiB worker reply. A field or retained source property has a 64 KiB
bound. A record can carry up to 1,024 properties and 2 MiB of retained text. The worker
uses the existing 120-second deadline, 125 seconds of CPU and 3 GiB memory ceiling.
The supervisor kills and reaps a cancelled, timed-out or oversized worker, and the parent
revalidates the reply before planning. File-level failures yield no plan. Record-level
rejections appear in preview. An authorized confirmation publishes the accepted records,
source state and report together. Unreferenced immutable objects left by an interrupted
commit follow M9's existing recovery policy.

## Interoperability evidence

Original manufacturer data and assets are kept outside the repository. Fixture XML and
JSON are synthetic and were checked against ETIM's published XSD and JSON Schema.

| Manufacturer | Official availability and access |
|---|---|
| Siemens | BMEcat/ETIM package generation in mySiePortal with a user account. [SiePortal user guide](https://mall.industry.siemens.com/docs/sieportal/SiePortal-User-Guide-English.pdf#page=23) |
| Schneider Electric | ETIM 10.0 partner Product Catalogue API. A public BMEcat or xChange file was not established. [Partner API](https://api-explorer.se.com/en) |
| ABB | Czech ABB publishes a BMEcat 2005/ETIM 9.0 ZIP. The direct fetch returned a transport error. [ABB catalogue downloads](https://nizke-napeti.cz.abb.com/cs/document/index/1) |
| Phoenix Contact | BMEcat with ETIM available from the My Phoenix Contact self-service. [BMEcat service](https://www.phoenixcontact.com/en-us/service-and-support/data-provisioning/bm-ecat) |
| WAGO | Swiss BMEcat form, with 5.0/ETIM 10.0 offered after submission. [WAGO catalogue request](https://www.wago.com/ch-de/lp-bmecat) |
| Rittal | Public Dutch BMEcat 4.0.3 ZIP. The XML exceeds the import limit. [Rittal price and article files](https://www.rittal.com/nl-nl/services/ebusiness/prijs-en-artikelbestanden) |
| Weidmüller | BMEcat/ETIM on request. [Weidmüller data service](https://www.weidmueller.com/int/service/electronics_catalogue_in_bmecat_and_other_formats.jsp) |
| SICK | BMEcat and ETIM can be requested for a tailored catalogue. [SICK catalogue service](https://cdn.sick.com/media/docs/7/97/697/special_information_sick_ebusiness_l%C3%B6sungen_en_im0063697.pdf#page=6) |
| Festo | BMEcat via customer procurement integration with customer-specific prices. [Festo e-procurement](https://www.festo.com/at/en/e/support/additional-services/e-procurement-id_1881440) |
| Finder | Public BMEcat download for data integration. Redistribution rights were not established. [Finder catalogue](https://cdn.findernet.com/en/worldwide/support/general-catalog/) |
| BERNSTEIN | Public electronic product data. The site restricts commercial copying and distribution. [Catalogue downloads](https://www.bernstein.eu/service/elektronische-produktinformationen) · [Copyright terms](https://www.bernstein.eu/impressum) |
| Doepke | Download listed with explicit permission requirement for use. The dataset was excluded from testing. [Doepke permissions](https://www.doepke.de/en/bmecat/) |

ETIM International's xChange 1.1 and 2.0 documentation packages and samples were reviewed.
The 1.x versions remain in use at some datapools, including 2BA and Install Data. Public,
manufacturer-origin xChange files in any version were not identified during this review.
The initial reader targets 2.0, whose published schema and sample are available. An xChange
manufacturer fixture or validation scope for 1.x can be reviewed once an authorized feed
is available. [2BA format support](https://www.2ba.nl/en/documentation/file-exchange/file-formats/etimxchange/) ·
[Install Data exchange formats](https://installdata.be/documentatie-1-bestandsuitwisseling/) ·
[ETIM xChange documentation](https://www.etim-international.com/downloads/)

### Local CLI catalogue runs

The CLI previewed, committed, verified and previewed the identical file again in a separate
temporary library for each vendor. These are elapsed times on the local Linux workstation
using the development build with no concurrent Cargo build. They include parsing, planning,
reporting and, in the apply column, the durable transaction. Peak resident set sizes are
reported for the measured process and its children as observed by GNU time. These are
development measurements.

| File | Version | Products read / accepted / rejected | Mapped / unmapped ETIM feature keys | Conflicts | Preview / apply / identical re-preview |
|---|---|---:|---:|---:|---|
| Finder 2026 English | BMEcat 2005, ETIM guideline 4.0, ETIM 8.0, UTF-8 | 5,859 / 5,859 / 0 | 16,726 / 119,045 | 0 | 22.59 s / 35.67 s / 28.48 s |
| BERNSTEIN 2026 German, edition 1.1 | BMEcat 2005, ETIM guideline 5.0, ETIM 10.0, Windows-1252 | 3,080 / 3,079 / 1 | 4,752 / 75,503 | 0 | 16.14 s / 24.38 s / 19.51 s |

- **Finder.** XML SHA-256 `1f5afa86441ebecdbd99bac984a4c11a77aea3d28da5b91d3eac376a6208214b`
  (32,033,204 bytes). The file leaves its catalogue ID and edition empty. All 5,859 rows
  were unchanged on re-preview, and object integrity verification reported no damage or
  missing objects. The mapped fields were device dimensions, NC contact count, IP rating
  and cabinet-ventilator power. Peak RSS by stage was 1,444,908 / 1,693,072 / 1,815,456 KiB.
  [Official Finder download](https://cdn.findernet.com/en/worldwide/support/general-catalog/)
- **BERNSTEIN.** XML SHA-256 `804dbd397a7d50a06ac06d4c00a06e54545befbfe7fb35e9c15f3baad209c347`
  (37,631,906 bytes). Row 140 was refused because the manufacturer name had surrounding
  whitespace. Two undefined Windows-1252 bytes in descriptions were reported and preserved
  as escapes. All 3,079 accepted rows were unchanged on re-preview, and object integrity
  verification reported no damage or missing objects. The mapped fields were device dimensions,
  NC contact count, IP rating, and patch-cord current and voltage. Peak RSS by stage was
  875,904 / 1,026,684 / 1,103,328 KiB.
  [Official BERNSTEIN download](https://www.bernstein.eu/service/elektronische-produktinformationen)
- **Rittal.** XML SHA-256 `b0add7615427955c6f0864e3521ffdf959778edd481180a0bff6bac361c44ef9`
  (137,650,168 bytes). BMEcat 2005, ETIM guideline 4.0 family with dynamic classification.
  The source contains 8,266 product elements. The size limit prevented parsing and left
  the test library untouched. [Official Rittal download](https://www.rittal.com/imf/none/60_2970/)

ETIM International's xChange 2.0 sample dated 27 November 2025 also previewed through the
CLI with one product, zero rejections and zero conflicts. Its SHA-256 is
`cf81492486cdd2c3a976e07dc901c45fa101fe95797ee6697364e7b56533e04e`.
It demonstrates standard interoperability with the publisher's reference sample.
[ETIM International documentation package](https://www.etim-international.com/downloads/)

### Workspace checks

Formatting, strict workspace Clippy and the whitespace check passed. The local Linux
workspace test run recorded 593 passes, zero failures and three ignored tests. This includes the CLI and desktop acceptance, parser security, existing M9 library and worker
regressions, release-baseline pinning and cumulative conveyor checks. Validation used Rust
1.100.1, the existing target cache and one Cargo process in the workstation's memory-limited
user scope. The pull request records the published head and hosted check results.

## Review boundary

Independent milestone review and owner acceptance remain pending. The initial typed mapping
covers the selected ETIM 8.0 and 10.0 class and feature tuples in the guide. Standard full exports can
be reimported, including after a source-side change. Large catalogues need a smaller
manufacturer export, and a field may remain source-only when its meaning or applicability
cannot be established. The application preserves URL and attachment metadata for review
and uses the existing procedures to add real assets. Production gates [#39](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/39),
[#51](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/51) and
[#61](https://github.com/kandyman991/ELECTRIC_STUDIO/issues/61) remain open.


## Independent milestone review (2 December 2026)

Original implementation reviewed at `ff56e4c5b382c2ff98c4246a5d945b7b6c579d04`
(PR #65); the original CI was green. The correction work integrates accepted C0 main
`c1f9c5f` (C0 merge `e09c01c`) without modifying C0's engineering or CAD contracts.

| Finding | Severity | Correction and regression evidence |
|---|---|---|
| F01 | High | A BMEcat static release label could still produce typed values when contradictory dynamic metadata or qualified XML attributes were present. Suppress typed mapping in these cases and preserve the original metadata. `contradictory_dynamic_metadata_and_qualified_xml_stay_source_only`. |
| F02 | High | Explicit same-product selection could override the exact product identity, cross manufacturer boundaries, or claim a product before its exact row. Reject mismatched/nonexistent/competing targets, and report a renumbering only when the number actually changes. `explicit_same_cannot_redirect_exact_identity_or_cross_manufacturers`. |
| F03 | High | The parent worker-reply validator allowed the wider model's typed specification vocabulary, not merely the fields admitted by these adapters. Limit accepted typed fields, units, value domains, mounting shape and duplicate identities. `untrusted_worker_reply_rejects_non_adapter_fields_and_duplicate_identity`. |
| F04 | Medium | An order-number alias could make preview promise an Add that the M9 uniqueness check would refuse at commit. Reject the conflicting row in preview; explicit same-maker reconciliation is allowed when unambiguous. `formats_share_exact_identity_revisions_and_verified_field_conflicts` now applies the resulting plan and verifies the existing product and library integrity. |
| F05 | Medium | A generic/custom table profile could misclassify structured manufacturer data. Reject noncommercial profiles and refuse exact matches to noncommercial products. `manufacturer_catalogues_cannot_use_noncommercial_table_profiles`. |

Independent checks of the local official English metric IXF files compared the class
revision, class/feature membership, units and supported enumerated values for all 10
ETIM 8.0 tuples and 69 ETIM 10.0 tuples against the documented mapping. No discrepancies
were found. The BMEcat dynamic-classification metadata rule is documented by the
[ETIM BMEcat 5.0 exchange-format guide](https://www.2ba.nl/documentatie/bestandsuitwisseling/bestandsformaten/bmecat-2005-etim-version-5-0/).
Import admission remains the existing person-reviewed M9 transaction: no automatic
verification, no asset fetching, no new project format, no CAD or connectivity edits.

### Corrected C0-integrated validation

- Formatting, strict workspace Clippy, workspace tests and whitespace validation on the
  corrected code: **621 passed, 0 failed, 3 ignored** (Linux).
- Fresh temporary libraries, using the same SHA-256-identified inputs as above:
  Finder 5,859 accepted / 0 rejected; BERNSTEIN 3,079 accepted / 1 rejected for
  surrounding whitespace in the manufacturer name. Both verified without missing,
  damaged or unreferenced objects. All 8,938 accepted rows were unchanged on
  identical reimport; zero conflicts. Mapped feature counts were unchanged.
- The xChange 2.0 official sample again previewed one accepted product, no conflicts.
  The oversized Rittal file was refused before reading its contents.
- No manufacturer files, derived catalogue libraries or original vendor assets are
  committed. These are interoperability and correctness observations, not qualified
  performance measurements or electrical safety approval.
- Acceptance requires the exact published corrective head to pass all hosted checks
  and to merge into main; the PR records the final evidence. C2 is accepted; MD4
  follows verified acceptance of MD1–MD3. Manufacturer-origin xChange, larger catalogues and broader mapping
  coverage remain limitations. Production gates #39, #51 and #61 stay open.

### C2 integration

PR #65 integrates accepted C2 main at `9090983`. Both catalogue and geometry workers
retain their contained entry points. The `catalogue_updates_preserve_authored_c2_geometry_and_pinned_bytes`
acceptance test uses the real contained catalogue worker and library take/publish paths:
an edition update revises the library product without replacing the authored geometry
object or changing a previously pinned project. MD4 geometry onboarding remains separate
from catalogue ingestion.
