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
        if operation is "focus" or operation is "recount" then
            if not frontmost then return ""
            set bookKey to id of front document
            if bookID is not "" and (bookKey as text) is not bookID then return ""
            set nested to {tables of active sheet of document id bookKey}
        else
            if bookID is "" then
                set bookKey to id of front document
            else
                set bookKey to bookID
            end if
            if tableName is "" then
                set nested to tables of sheets of document id bookKey
            else
                set nested to (tables whose name is tableName) of sheets of document id bookKey
            end if
        end if
        set found to {}
        repeat with inner in nested
            repeat with grid in inner
                if (operation is not "focus" and operation is not "recount") or tableName is "" or name of grid is tableName then set end of found to contents of grid
            end repeat
        end repeat
        if (count of found) is 0 then return "error:No table named " & tableName
        if (count of found) > 1 then return "error:More than one table named " & tableName
        set frame to ""
        set measured to operation is "snapshot" or operation is "survey"
        if measured then
            try
                if bookID is "" or id of document of front window is bookKey then set frame to "front"
            end try
        end if
        tell item 1 of found
            if operation is "recount" then
                set picked to selection range
                if count of rows of picked is not 1 then return ""
                set pickedRow to address of row of cell 1 of picked
                considering case
                    if my cellText(value of cell 1 of row pickedRow) is not expectedRowKey then return ""
                end considering
            end if
            if operation is "grid" or operation is "focus" or operation is "recount" or measured then
                set layout to ""
                if measured then
                    set columnWidths to width of every column
                    set layout to my joined(columnWidths, 100) & (character id 31) & my joined(height of every row, 100) & (character id 31) & frame & (character id 31)
                    set across to count of columnWidths
                else
                    set across to column count
                end if
                set flat to value of every cell
                set texts to {}
                repeat with entry in flat
                    set end of texts to my cellText(contents of entry)
                end repeat
                if operation is "focus" then
                    set marker to "focus:" & (name of selection range)
                else
                    set marker to operation & ":" & bookKey
                end if
                set AppleScript's text item delimiters to (character id 31)
                return marker & (character id 31) & layout & across & (character id 31) & (texts as text)
            end if
            if operation is not "write" then return "error:Unknown operation " & operation
            if expectedSelection is not "" then
                if not frontmost of application id "com.apple.Numbers" then return "changed"
                if id of front document of application id "com.apple.Numbers" is not bookKey then return "changed"
                if (id of front window of application id "com.apple.Numbers") is not expectedWindow then return "changed"
                if name of selection range is not expectedSelection then return "changed"
            end if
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
            if expectedSelection is not "" then
                if (id of front window of application id "com.apple.Numbers") is not expectedWindow then return "changed"
                if name of selection range is not expectedSelection then return "changed"
                if not frontmost of application id "com.apple.Numbers" then return "changed"
            end if
            repeat with edit in edits
                set {r, c, rowKey, headerText, oldValue, newValue} to contents of edit
                set value of cell c of row r to newValue
            end repeat
            try
                set {r, c} to items 1 thru 2 of last item of edits
                set selection range to range (name of cell c of row r)
            end try
            return "filled"
        end tell
    on error message number code
        if operation is "focus" then return ""
        if (count of documents) is 0 then return "error:No Numbers document is open"
        return "error:" & message
    end try
end tell

on joined(amounts, scale)
    set scaled to {}
    repeat with entry in amounts
        set end of scaled to (round ((contents of entry) * scale))
    end repeat
    set AppleScript's text item delimiters to ","
    set joinedText to scaled as text
    set AppleScript's text item delimiters to ""
    return joinedText
end joined

on cellText(entry)
    if entry is missing value then return ""
    return entry as text
end cellText
