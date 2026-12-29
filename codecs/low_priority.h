// Put in front of every source file of the encoders (gcc -include), so that
// their threads give way to whatever else runs on the PC.
#ifndef FRC_LOW_PRIORITY_H
#define FRC_LOW_PRIORITY_H
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <process.h>
static __attribute__((unused)) HANDLE frc_thread(SECURITY_ATTRIBUTES *a, SIZE_T stack, LPTHREAD_START_ROUTINE run, void *with, DWORD flags, DWORD *id) {
    HANDLE t = CreateThread(a, stack, run, with, flags, id);
    if (t) SetThreadPriority(t, THREAD_PRIORITY_BELOW_NORMAL);
    return t;
}
static __attribute__((unused)) uintptr_t frc_begin(void *a, unsigned stack, unsigned(__stdcall *run)(void *), void *with, unsigned flags, unsigned *id) {
    uintptr_t t = _beginthreadex(a, stack, run, with, flags, id);
    if (t) SetThreadPriority((HANDLE)t, THREAD_PRIORITY_BELOW_NORMAL);
    return t;
}
#define CreateThread frc_thread
#define _beginthreadex frc_begin
#endif
