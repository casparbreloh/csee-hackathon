set sample to {{"Request", "Supplier", "Category", "Queue"}, ¬
    {"P-100", "Atlas Paper", "New vendor", "Vendor review"}, ¬
    {"P-101", "Studio West", "Renewal", "Purchasing"}, ¬
    {"P-102", "Pacific Press", "Renewal", "Purchasing"}, ¬
    {"P-103", "Beacon Labs", "New vendor", "Vendor review"}, ¬
    {"P-104", "Northstar Print", "New vendor"}}

tell application id "com.apple.Numbers"
    if operation is "create" then
        activate
        set book to make new document with properties {document template:template id "Application/Blank/Traditional"}
        set name of sheet 1 of book to "Intake"
        tell table 1 of sheet 1 of book
            set name to "Purchase requests"
            set header column count to 0
            set column count to 4
            set row count to count of sample
            set width of column 1 to 115
            set width of column 2 to 200
            set width of column 3 to 160
            set width of column 4 to 190
            set height of every row to 44
            set font size of cell range to 15
            set vertical alignment of cell range to center
            set background color of row 1 to {6500, 16300, 25600}
            set text color of row 1 to {65535, 65535, 65535}
            repeat with r from 1 to count of sample
                set entries to item r of sample
                repeat with c from 1 to count of entries
                    set value of cell c of row r to item c of entries
                end repeat
            end repeat
            set selection range to range "D5"
        end tell
        return id of book
    end if

    if operation is "grid" or operation is "write" or operation is "layout" then
        try
            if (count of documents) is 0 then return "error:No Numbers document is open"
            if bookID is "" then
                set book to front document
            else
                set book to first document whose id is bookID
            end if
            set found to {}
            repeat with candidate in sheets of book
                repeat with grid in tables of candidate
                    if tableName is "" or name of grid is tableName then set end of found to contents of grid
                end repeat
            end repeat
            if (count of found) is 0 then return "error:No table named " & tableName
            if (count of found) > 1 then return "error:More than one table named " & tableName
            tell item 1 of found
                if operation is "layout" then
                    set {tableLeft, tableTop} to position
                    set columnWidths to width of every column
                    set rowHeights to height of every row
                    set widths to {}
                    repeat with i from 1 to count of columnWidths
                        set end of widths to (round ((item i of columnWidths) * 100))
                    end repeat
                    set heights to {}
                    repeat with i from 1 to count of rowHeights
                        set end of heights to (round ((item i of rowHeights) * 100))
                    end repeat
                    set AppleScript's text item delimiters to ","
                    set widths to widths as text
                    set heights to heights as text
                    set AppleScript's text item delimiters to (character id 31)
                    return "layout:" & ({round (tableLeft * 100), round (tableTop * 100), widths, heights} as text)
                end if
                if operation is "grid" then
                    set across to column count
                    set flat to value of every cell
                    set texts to {}
                    repeat with entry in flat
                        set end of texts to my cellText(contents of entry)
                    end repeat
                    set AppleScript's text item delimiters to (character id 31)
                    return "grid:" & across & (character id 31) & (texts as text)
                end if
                if bookID is not "" then
                    if name of selection range is not "C6:C6" or row count is not (count of sample) or column count is not 4 then return "changed"
                    set expected to {}
                    repeat with entries in sample
                        set expected to expected & contents of entries
                    end repeat
                    considering case
                        if (value of every cell of range "A1:D6") is not (expected & {missing value}) then return "changed"
                    end considering
                end if
                considering case
                    repeat with edit in edits
                        set {r, c, rowKey, oldValue, newValue} to contents of edit
                        if my cellText(value of cell 1 of row r) is not rowKey then return "changed"
                        if my cellText(value of cell c of row r) is not oldValue then return "changed"
                        if formula of cell c of row r is not missing value then return "changed"
                    end repeat
                end considering
                repeat with edit in edits
                    set {r, c, rowKey, oldValue, newValue} to contents of edit
                    set value of cell c of row r to newValue
                end repeat
                try
                    set {r, c} to items 1 thru 2 of item 1 of edits
                    set selection range to range (name of cell c of row r)
                end try
                return "filled"
            end tell
        on error message number code
            return "error:" & message
        end try
    end if

    try
        if not frontmost or (count of documents) is 0 then return ""
        set book to front document
        if id of book is not bookID or name of active sheet of book is not "Intake" then return ""
        tell table "Purchase requests" of sheet "Intake" of book
            if operation is "check" then
                if name of selection range is not "C6:C6" then return ""
            end if
            if row count is not (count of sample) or column count is not 4 then return ""
            set expected to {}
            repeat with entries in sample
                set expected to expected & contents of entries
            end repeat
            set queueValue to missing value
            if operation is "read" then set queueValue to "Vendor review"
            set cellsNow to value of every cell of range "A1:D6"
            considering case
                if cellsNow is not (expected & {queueValue}) then return ""
            end considering
            if formula of cell "D6" is not missing value then return ""
            if operation is "read" then return last item of cellsNow
            if operation is "probe" then return "ready"
            set AppleScript's text item delimiters to tab
            return items 5 thru -2 of cellsNow as text
        end tell
    on error number -1728
        return ""
    end try
end tell

on cellText(entry)
    if entry is missing value then return ""
    return entry as text
end cellText
