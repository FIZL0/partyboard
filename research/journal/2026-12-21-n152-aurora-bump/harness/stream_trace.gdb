set pagination off
set breakpoint pending on
handle SIGPIPE nostop noprint
handle SIGUSR1 nostop noprint
handle SIGUSR2 nostop noprint
tbreak omMain
run
break partyboard_audio_read_async if 'netplay.c'::frame >= 80440 && 'netplay.c'::frame <= 80452
commands
silent
printf "Q %u lf=%llu len=%d ofs=%d state=%d\n", 'netplay.c'::frame, '(anonymous namespace)::sLockedFrames', length, offset, fileInfo->cb.state
continue
end
break msmStreamDvdCallback if 'netplay.c'::frame >= 80440 && 'netplay.c'::frame <= 80452
commands
silent
printf "CB1 %u lf=%llu result=%d state=%d\n", 'netplay.c'::frame, '(anonymous namespace)::sLockedFrames', result, fileInfo->cb.state
continue
end
break msmStreamDvdCallback2 if 'netplay.c'::frame >= 80440 && 'netplay.c'::frame <= 80452
commands
silent
printf "CB2 %u lf=%llu result=%d state=%d\n", 'netplay.c'::frame, '(anonymous namespace)::sLockedFrames', result, fileInfo->cb.state
continue
end
break msmStreamActivateStream if 'netplay.c'::frame >= 80440 && 'netplay.c'::frame <= 80452
commands
silent
printf "ACT %u lf=%llu\n", 'netplay.c'::frame, '(anonymous namespace)::sLockedFrames'
bt 4
continue
end
break msmStreamUpdateFunc if 'netplay.c'::frame >= 80440 && 'netplay.c'::frame <= 80452
commands
silent
printf "U %u lf=%llu len1=%u user=%u\n", 'netplay.c'::frame, '(anonymous namespace)::sLockedFrames', len1, user
continue
end
break msmSysRegularProc if 'netplay.c'::frame >= 80440 && 'netplay.c'::frame <= 80452
commands
silent
printf "FRAME %u lf=%llu\n", 'netplay.c'::frame, '(anonymous namespace)::sLockedFrames'
continue
end
continue
