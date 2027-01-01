/* mGBA's pins of a cartridge, with the clock there asking here what time it is for the person. Ours, apart from what it includes. */
#include <stdint.h>
#include <time.h>

struct tm* game_localtime(const time_t* at, struct tm* date);

#define localtime_r game_localtime
#include "../upstream/src/gba/cart/gpio.c"
#undef localtime_r

struct tm* localtime_r(const time_t* at, struct tm* date);

/* How many seconds the wall is ahead of the world while a game with a cable runs on this thread. Each of two computers would
 * otherwise go by its own time zone, where an hour may even be missing. */
static __declspec(thread) const int64_t* wall;

void clock_on_wall(const int64_t* ahead) {
	wall = ahead;
}

struct tm* game_localtime(const time_t* at, struct tm* date) {
	if (!wall) {
		return localtime_r(at, date);
	}
	time_t there = (time_t) ((uint64_t) *at + (uint64_t) *wall);
	return gmtime_s(date, &there) ? NULL : date;
}
