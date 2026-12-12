tell application id "com.apple.Numbers"
    if not frontmost or (count of documents) is 0 then return ""
    set bookKey to id of front document
    set windowNumber to id of front window
    set matches to {}
    repeat with candidate in tables of active sheet of front document
        try
            set areaName to name of selection range of candidate
            if areaName is not missing value and areaName is not "" then
                if (row count of candidate) * (column count of candidate) > 8192 then return ""
                set end of matches to {bookKey, windowNumber, name of candidate, areaName}
            end if
        end try
    end repeat
    if (count of matches) is not 1 then return ""
    set AppleScript's text item delimiters to (character id 31)
    return (item 1 of matches) as text
end tell
