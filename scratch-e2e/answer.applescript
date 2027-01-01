-- Answers every question macOS is showing about who opens a file type.
-- The one argument is the start of the button's label: "Use" or "Keep".
on run argv
    set wanted to item 1 of argv
    set report to ""
    tell application "System Events"
        repeat with p in (processes whose name is "CoreServicesUIAgent")
            repeat 12 times
                if (count of windows of p) is 0 then exit repeat
                set clicked to false
                set w to window 1 of p
                repeat with e in (entire contents of w)
                    try
                        if class of e is button then
                            set label to (name of e as text)
                            if label is "missing value" then set label to (description of e as text)
                            if label starts with wanted then
                                set words to ""
                                repeat with t in (static texts of w)
                                    try
                                        set words to words & (value of t as text) & " "
                                    end try
                                end repeat
                                set report to report & "clicked [" & label & "] on: " & words & linefeed
                                click e
                                set clicked to true
                                exit repeat
                            end if
                        end if
                    end try
                end repeat
                if not clicked then
                    set report to report & "no such button; window holds: " & (count of (entire contents of w)) & linefeed
                    exit repeat
                end if
                delay 1
            end repeat
        end repeat
    end tell
    return report
end run
