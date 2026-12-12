tell application id "com.apple.Numbers"
    if operation is "create" then
        activate
        set book to make new document with properties {document template:template id "Application/Blank/Traditional"}
        set name of sheet 1 of book to sheetName
        tell table 1 of sheet 1 of book
            set name to tableName
            set header column count to 0
            set column count to count of item 1 of sample
            set row count to count of sample
            repeat with c from 1 to count of widths
                set width of column c to item c of widths
            end repeat
            set height of every row to 44
            set font size of cell range to 15
            set vertical alignment of cell range to center
            set background color of row 1 to {6500, 16300, 25600}
            set text color of row 1 to {65535, 65535, 65535}
            repeat with r from 1 to count of sample
                set entries to item r of sample
                repeat with c from 1 to count of entries
                    if item c of entries is not "" then set value of cell c of row r to item c of entries
                end repeat
            end repeat
            set selection range to range selectCell
        end tell
        return id of book
    end if

    try
        if (count of documents) is 0 then return "error:No Numbers document is open"
        if operation is "focus" then
            if not frontmost then return ""
            set book to front document
            if bookID is not "" and id of book is not bookID then return ""
            set candidates to {active sheet of book}
        else
            if bookID is "" then
                set book to front document
            else
                set book to first document whose id is bookID
            end if
            set candidates to sheets of book
        end if
        set found to {}
        repeat with candidate in candidates
            repeat with grid in tables of candidate
                if tableName is "" or name of grid is tableName then set end of found to contents of grid
            end repeat
        end repeat
        if (count of found) is 0 then return "error:No table named " & tableName
        if (count of found) > 1 then return "error:More than one table named " & tableName
        tell item 1 of found
            if operation is "layout" then
                set kept to missing value
                try
                    set kept to name of selection range
                end try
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
                if kept is not missing value then
                    try
                        set selection range to range kept
                    end try
                end if
                set AppleScript's text item delimiters to (character id 31)
                return "layout:" & ({round (tableLeft * 100), round (tableTop * 100), widths, heights} as text)
            end if
            if operation is "grid" or operation is "focus" then
                set across to column count
                set flat to value of every cell
                set texts to {}
                repeat with entry in flat
                    set end of texts to my cellText(contents of entry)
                end repeat
                if operation is "focus" then
                    set marker to "focus:" & (name of selection range)
                else
                    set marker to "grid:" & (id of book)
                end if
                set AppleScript's text item delimiters to (character id 31)
                return marker & (character id 31) & across & (character id 31) & (texts as text)
            end if
            if operation is not "write" then return "error:Unknown operation " & operation
            set {expectedRows, expectedColumns} to tableShape
            if row count is not expectedRows or column count is not expectedColumns then return "changed"
            set keys to value of every cell of column 1
            considering case
                repeat with edit in edits
                    set {r, c, rowKey, headerText, oldValue, newValue} to contents of edit
                    set matches to 0
                    repeat with entry in keys
                        if my cellText(contents of entry) is rowKey then set matches to matches + 1
                    end repeat
                    if matches is not 1 then return "changed"
                    if my cellText(value of cell 1 of row r) is not rowKey then return "changed"
                    if my cellText(value of cell c of row 1) is not headerText then return "changed"
                    if my cellText(value of cell c of row r) is not oldValue then return "changed"
                    if formula of cell c of row r is not missing value then return "changed"
                end repeat
            end considering
            repeat with edit in edits
                set {r, c, rowKey, headerText, oldValue, newValue} to contents of edit
                set value of cell c of row r to newValue
            end repeat
            try
                set {r, c} to items 1 thru 2 of item 1 of edits
                set selection range to range (name of cell c of row r)
            end try
            return "filled"
        end tell
    on error message number code
        if operation is "focus" then return ""
        return "error:" & message
    end try
end tell

on cellText(entry)
    if entry is missing value then return ""
    return entry as text
end cellText
