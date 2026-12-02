# Manufacturer catalogue import

Electric Studio imports a manufacturer catalogue into a component library for engineering
review. Each preview uses the existing M9 manufacturer registry, product identity resolver,
source snapshots, conflicts and immutable library revisions. See [Component library](LIBRARY.md).

## Supported files

| Input | Supported document and transaction | Required for admission |
|---|---|---|
| BMEcat XML | `BMECAT version="2005"` with namespace `https://www.etim-international.com/bmecat/50` (ETIM guideline 5.0 family) or `https://www.etim-international.com/bmecat/40` (4.0 family). The base 2005 subset also accepts `http://www.bmecat.org/bmecat/2005`, `http://www.bmecat.org/bmecat/2005fd` and namespace-free XML. `T_NEW_CATALOG` is supported. `T_NEW_PRODUCTDATA` is supported under ETIM 5.0. | One header with catalogue and supplier name, one recognized transaction and at least one product. Each admitted product requires a supplier PID, product details and explicit manufacturer name and PID. When present, `UDX.EDXF.VERSION` must match the namespace. |
| ETIM xChange JSON | `SchemaVersion: "2.0"` and `CatalogueType: "FULL"`, per the 27 November 2025 schema. | Catalogue ID, validity start, language list, supplier and product hierarchy. Each admitted product requires string `ManufacturerName` and `ManufacturerProductNumber`. Trade items require a string `SupplierItemNumber` in `ItemIdentification`. |

Use a plain file. XML accepts UTF-8 (optional BOM), declared Windows-1252/CP1252 and
declared ISO-8859-1. Undefined Windows-1252 bytes are reported and retained as escaped
source data. Text containing control characters stays out of the canonical description.
JSON accepts UTF-8 (optional BOM). Ask for a UTF-8 full export when
a file uses another encoding, BMEcat 1.2/2005.1/2005.2, a BMEcat update transaction,
xChange 1.x, or xChange `CHANGE`. The importer checks document shape, identity and the
subset it interprets. Use the publisher's validation tools for complete schema or
country-specific certification. Input limits and the compatibility evidence are in
[Manufacturer data review](MANUFACTURER_DATA_REVIEW.md).

ETIM 4.0 and 5.0 identify the XML guideline, separately from BMEcat 2005 and the
classification release such as `ETIM-10.0`. The December 2024 guideline package is labelled
5.0.2 and includes the 5.0.1 XSD, which still declares `UDX.EDXF.VERSION` as `5.0`. The parser
also accepts matching patch declarations from those guideline families. The 2.0 xChange
specification identifies its classification release independently in each classification.
[Official BMEcat downloads](https://www.bme.de/services/bmecat/downloads_BMEcat/) ·
[ETIM guideline and schema packages](https://www.etim-international.com/downloads/) ·
[ETIM BMEcat 4.0.3](https://www.etim-international.com/revision-release-etim-bmecat-guideline-2/) ·
[xChange 2.0 release](https://www.etim-international.com/etim-xchange-version-2-0-officially-released/)

## Preview and commit

In the desktop **Component library** panel, select the library, enter the path to the
XML or JSON file and a stable source name, and choose **Preview** in the **Import list** row. Review the
accepted and rejected rows, proposed changes and unresolved conflicts. Confirm the
preview to publish the library revision and its report.

From the CLI, create a library if needed, preview, then set `plan_hash` to the hash from the review.

```sh
ecad library create company-parts "Company parts"
ecad library import company-parts manufacturer.xml --source "Manufacturer direct"
ecad library import company-parts manufacturer.xml --source "Manufacturer direct" --apply --expect "$plan_hash"
ecad library reports company-parts
```

Use the same source name for subsequent editions of the same feed. The source name
selects the saved profile and last imported values. Assign different source names to
independent supplier feeds. The structured readers follow the format's field names,
language and numeric rules. The CSV and Excel column mapping, default manufacturer,
sheet and unknown-column options apply to table imports.

Product identity uses the registered manufacturer (including recorded aliases) and the
exact manufacturer order number. For example, `00017` and `17` are distinct order numbers.
Supplier numbers and GTINs remain source properties, including GTINs on trade and packaging
records. Each manufacturer and exact order number can occur once per file. When independent
suppliers list the same product, import them as separate feeds. Preview shows up to ten
similar order numbers per structured import row. A collision with an existing order-number
alias is rejected in preview rather than matched automatically or left to fail at commit.
Reconcile the alias explicitly before creating a distinct product. A documented renumbering
can be reconciled with `--same <row>=same:<id>` only for an existing commercial product of
the same manufacturer, without displacing an exact match in this or another row. Keeping
the current number does not create an old-number alias. Structured catalogues require a
commercial import profile; generic and custom table profiles are refused. Resolve updated fields with
`--decide <product-id>/<field>=ours|theirs` before applying the resulting preview hash. A
new value for a verified library field always requires this decision. An absent value
leaves the existing field in place. A second import of the same values can record another
import report without producing another product revision.

The canonical description uses the catalogue's default or first language, with a fallback
to the first description. Source descriptions and their language tags are kept. Supplier
and manufacturer metadata, trade and packaging data, classifications, relationships and
attachment locations are available as `catalogue/…` source specifications. Relationships
and attachments require separate engineering work to become live product references or
assets. A library import publishes to the library only. Use the existing **Take** and
**Refresh** workflows to select a library revision in a project. Imports enter the normal
compatibility and release-verification checks as imported data.

## ETIM technical mapping

The table uses ETIM International's **English all-sectors metric IXF** releases 8.0
(2 November 2020) and 10.0 (5 December 2024). It binds each class and feature to the
meaning and unit published for that release. Other ETIM releases, dynamic releases and
inconsistent explicit xChange class revisions retain their source properties without typed
mapping. XML feature
units can be omitted as the guideline allows, or use the matching code or exact unit symbol.
When a source supplies a qualifier, incompatible unit, range, conflicting duplicate
feature, mixed values, or qualified XML classification/feature attributes, the original
is retained as a source specification. A BMEcat product carrying dynamic-release metadata
stays source-only even if it also declares a static ETIM release. A typed value has the
existing M9 field provenance. Each supporting ETIM feature has its own
source specification under `catalogue/feature/<format>/<release>/<class>/<feature>`.

| ETIM 10.0 classes | Feature | Source meaning and unit | Electric Studio field |
|---|---|---|---|
| EC000003, EC000042, EC000905, EC001855 | EF000228 | Rated voltage, EU570079 (V) | `rated_voltage`, V |
| EC000003, EC000042, EC000905 | EF000227 | Rated current, EU570459 (A) | `rated_current`, A |
| EC001855 | EF008250 | Rated current of sensor-actuator patch cord, EU570459 (A) | `rated_current`, A |
| EC000042, EC000905 | EF008618 | Number of poles (total), unitless | `poles` |
| EC000003, EC000074 | EF001391 | Number of poles, unitless | `poles` |
| EC000320, EC000737 | EF007051 | Rated power of cabinet ventilator/heater, EU570054 (W) | `power`, converted to kW |
| EC000003, EC000905 | EF005455 | Frequency, EV008013 (50 Hz) and EV008017 (60 Hz) | `frequency`, Hz |
| EC000003, EC000030, EC000042, EC000058, EC000074, EC000320, EC000905, EC001258, EC001437, EC001855, EC002033, EC002544, EC002591, EC002593 | EF005474 | Degree of protection (IP), supported EV codes below | `ip_rating` |
| EC000003, EC000905 | EF000003 | Mounting method, EV000242 (DIN rail) | Generic DIN rail mounting, rail size unspecified |
| EC000189 | EF000029 | Contacts, EV000490 (one NC) and EV000462 (one NO) | `contact`, NC or NO |
| EC000030, EC001258, EC001437, EC002033, EC002591, EC002593 | EF008255 | Number of normally closed contacts, unitless | `nc_contacts` |
| EC000003 | EF008808 / EF008809 / EF008810 | Overall device width / height / depth, EU570448 (mm) | Width / height / depth, mm |
| EC000058, EC000066, EC000074, EC000189, EC000320, EC000599, EC001258, EC001437, EC002622 | EF000008 / EF000040 / EF000049 | Width / height / depth, EU570448 (mm) | Width / height / depth, mm |

For ETIM 8.0, only the rows for EC000320 and EC001437 apply. These are rated power
(EC000320), normally closed contact count (EC001437), degree of protection, and overall
dimensions (both classes).

Initial IP value codes are EV006405 (IP20), EV006409 (IP2X), EV006418 (IP44),
EV006419 (IP54), EV006420 (IP55), EV006421 (IP65), EV006422 (IP66), and EV006423 (IP67).
The applicable listed codes for EC000058 exclude IP2X. Those for EC001855 exclude IP20,
IP2X and IP44.

The adapters retain class-specific current and power values qualified by voltage,
utilization category or frequency with their original data. They also retain built-in
depth, breaking capacity, frequency ranges and contact counts that lack an equivalent
model field. Contact data supplies no terminal numbers or symbol pattern.

Mapping data comes from ETIM International's ETIM 8.0 and 10.0 English metric classification under the
[Open Data Commons Attribution License 1.0](https://opendatacommons.org/licenses/by/1-0/).
[Official classification downloads](https://www.etim-international.com/downloads/) ·
[ETIM classification licence](https://www.etim-international.com/classification/license-info/)
