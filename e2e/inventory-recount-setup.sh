#!/usr/bin/env bash
set -euo pipefail

fixtures="$(cd "$(dirname "${BASH_SOURCE[0]}")/fixtures/inventory-recount" && pwd)"
scratch="$(mktemp -d "${TMPDIR:-/tmp}/carry-inv02.XXXXXX")"
mail="$scratch/Mail"
mkdir "$mail"
cp "$fixtures/0417-A-03.txt" "$scratch/"

cp "$fixtures/"{01-initial,02-other-bin,03-recount}.eml "$mail/"

book="$scratch/Inventory recount.numbers"
printf 'Fictional INV-02 files: %s\n' "$scratch"
osascript - "$fixtures/Inventory recount.csv" "$book" <<'OSA'
on run argv
    set sourceFile to POSIX file (item 1 of argv)
    set targetFile to POSIX file (item 2 of argv)
    set fixtureRows to paragraphs of (read sourceFile as «class utf8»)
    set columnWidths to {120, 60, 55, 75, 70, 75, 90, 175, 100}
    tell application id "com.apple.Numbers"
        activate
        set book to make new document with properties {document template:template id "Application/Blank/Traditional"}
        set name of sheet 1 of book to "Inventory"
        tell table 1 of sheet 1 of book
            set name to "Stock count"
            set header row count to 1
            set header column count to 0
            set row count to 3
            set column count to 9
            set format of range "B2:B3" to «constant NMCTctxt»
            repeat with c from 1 to 9
                set width of column c to item c of columnWidths
            end repeat
            repeat with r from 1 to 3
                set entries to my csvColumns(item r of fixtureRows)
                repeat with c from 1 to 9
                    set entry to item c of entries
                    if entry is not "" then
                        if r > 1 and c = 4 then
                            set value of cell c of row r to (entry as integer)
                        else
                            set value of cell c of row r to entry
                        end if
                    end if
                end repeat
            end repeat
            if (value of cell "B2" as text) is not "0417" or (value of cell "B3" as text) is not "0417" then
                error "The SKU column did not retain the leading zeros."
            end if
            set selection range to range "A1"
        end tell
        save book in targetFile
    end tell
end run

on csvColumns(lineText)
    set previous to AppleScript's text item delimiters
    set AppleScript's text item delimiters to ","
    set entries to text items of lineText
    set AppleScript's text item delimiters to previous
    return entries
end csvColumns
OSA

open "$scratch"
open -b com.apple.mail "$mail/03-recount.eml" "$mail/02-other-bin.eml" "$mail/01-initial.eml"
printf 'Numbers workbook: %s\nStart or leave Carry running, then begin with 01-initial.eml. Nothing was sent.\n' "$book"
