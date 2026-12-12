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

    try
        if not frontmost or (count of documents) is 0 then return ""
        set book to front document
        if id of book is not bookID or name of active sheet of book is not "Intake" then return ""
        tell table "Purchase requests" of sheet "Intake" of book
            if operation is "check" or operation is "fill" then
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
            if operation is "fill" then
                set value of cell "D6" to "Vendor review"
                try
                    set selection range to range "D6"
                end try
                return "filled"
            end if
            set AppleScript's text item delimiters to tab
            return items 5 thru -2 of cellsNow as text
        end tell
    on error number -1728
        return ""
    end try
end tell
