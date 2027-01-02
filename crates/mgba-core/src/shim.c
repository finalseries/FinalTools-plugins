/* The few things that `lib.rs` asks of mGBA. Ours: it calls mGBA and has nothing of its source. */
#include <mgba/core/core.h>
#include <mgba/core/log.h>
#include <mgba/core/serialize.h>
#include <mgba/gba/interface.h>
#include <mgba/internal/gba/gba.h>
#include <mgba/internal/gba/sio/lockstep.h>
#include <mgba-util/audio-buffer.h>
#include <mgba-util/memory.h>
#include <mgba-util/vfs.h>

struct Game {
	struct mCore* core;
	/* What the game has saved, as the file of an emulator would have it. */
	struct VFile* save;
	bool (*close)(struct VFile*);
};

static void say_nothing(struct mLogger* logger, int category, enum mLogLevel level, const char* format, va_list args) {
	(void) logger;
	(void) category;
	(void) level;
	(void) format;
	(void) args;
}

static struct mLogger silent = { .log = say_nothing };

void game_setup(void) {
	mLogSetDefaultLogger(&silent);
}

/* mGBA writes the clock of a cartridge into the save just before it closes that, which is when it is to be read. */
static bool stay_open(struct VFile* file) {
	(void) file;
	return true;
}

void game_close(struct Game* game) {
	mCoreConfigDeinit(&game->core->config);
	game->core->deinit(game->core);
	if (game->save) {
		game->close(game->save);
	}
	free(game);
}

/* `rom` and `pixels` outlive the game. */
struct Game* game_open(const void* rom, size_t size, const void* save, size_t saved, mColor* pixels, size_t stride, size_t frames) {
	struct VFile* file = VFileFromConstMemory(rom, size);
	if (!file) {
		return NULL;
	}
	struct mCore* core = mCoreFindVF(file);
	if (!core) {
		file->close(file);
		return NULL;
	}
	struct Game* game = calloc(1, sizeof(*game));
	if (!game || !core->init(core)) {
		free(game);
		file->close(file);
		return NULL;
	}
	game->core = core;
	mCoreInitConfig(core, NULL);
	core->setVideoBuffer(core, pixels, stride);
	core->setAudioBufferSize(core, frames);
	if (!core->loadROM(core, file)) {
		game_close(game);
		return NULL;
	}
	game->save = VFileMemChunk(save, saved);
	game->close = game->save->close;
	game->save->close = stay_open;
	core->loadSave(core, game->save);
	core->reset(core);
	return game;
}

/* Writes what is left to write into the save. The game does not go on after it. */
void game_end(struct Game* game) {
	game->core->unloadROM(game->core);
}

void game_frame(struct Game* game, uint32_t keys) {
	game->core->setKeys(game->core, keys);
	game->core->runFrame(game->core);
}

void game_size(struct Game* game, unsigned* width, unsigned* height) {
	game->core->currentVideoSize(game->core, width, height);
}

int game_is_gba(struct Game* game) {
	return game->core->platform(game->core) == mPLATFORM_GBA;
}

unsigned game_rate(struct Game* game) {
	return game->core->audioSampleRate(game->core);
}

size_t game_sound(struct Game* game, int16_t* to, size_t frames) {
	return mAudioBufferRead(game->core->getAudioBuffer(game->core), to, frames);
}

size_t game_saved(struct Game* game, void* to, size_t room) {
	size_t size = game->save->size(game->save);
	if (to && size <= room) {
		game->save->seek(game->save, 0, SEEK_SET);
		game->save->read(game->save, to, size);
	}
	return size;
}

/* The moment, with the save in it. `give` gets it once. */
int game_moment(struct Game* game, void (*give)(void*, const void*, size_t), void* context) {
	struct VFile* file = VFileMemChunk(NULL, 0);
	int ok = file && mCoreSaveStateNamed(game->core, file, SAVESTATE_SAVEDATA);
	if (ok) {
		size_t size = file->size(file);
		void* all = file->map(file, size, MAP_READ);
		give(context, all, size);
		file->unmap(file, all, size);
	}
	if (file) {
		file->close(file);
	}
	return ok;
}

int game_go_to(struct Game* game, const void* moment, size_t size, int with_save) {
	struct VFile* file = VFileFromConstMemory(moment, size);
	if (!file) {
		return 0;
	}
	/* Of a moment that it refuses, as one of another game, mGBA takes the save all the same. So it is asked first. */
	void* state = mCoreExtractState(game->core, file, NULL);
	int ok = state && game->core->loadState(game->core, state);
	if (state) {
		mappedMemoryFree(state, game->core->stateSize(game->core));
	}
	ok = ok && mCoreLoadStateNamed(game->core, file, with_save ? SAVESTATE_SAVEDATA : 0);
	file->close(file);
	if (ok) {
		/* What was to be heard belongs to where it was. */
		mAudioBufferClear(game->core->getAudioBuffer(game->core));
	}
	return ok;
}

/* Two consoles with a cable between them, on one thread: when one has to wait for the other, mGBA says so, and it is not run
 * until it is woken. What comes of the same buttons is the same each time, on every computer. */
struct Seat {
	struct mLockstepUser user;
	struct GBASIOLockstepDriver driver;
	struct Game* game;
	struct mCore* other;
	int number;
	bool sleeps;
	/* The picture that it is to get to. */
	uint32_t to;
	int64_t ahead;
};

struct Cable {
	struct GBASIOLockstepCoordinator middle;
	struct Seat seats[2];
};

/* In milliseconds since 1970 what the computer's says; in seconds how much the wall is ahead of that, and the cartridge behind. */
struct Clock {
	int64_t computer;
	int64_t ahead;
	int64_t late;
};

void clock_on_wall(const int64_t* ahead);

static void seat_sleep(struct mLockstepUser* user) {
	((struct Seat*) user)->sleeps = true;
}

static void seat_wake(struct mLockstepUser* user) {
	struct Seat* seat = (struct Seat*) user;
	seat->sleeps = false;
	/* It is the other one that runs now. Where its game waits for the next picture, it would go there in one go. */
	GBAInterrupt(seat->other->board);
}

static int seat_number(struct mLockstepUser* user) {
	return ((struct Seat*) user)->number;
}

/* How many seconds the clock of the cartridge is behind the computer's, by what came with the save. mGBA takes that for a time
 * where this computer is, so it is right only where it was written. */
int64_t game_late(struct Game* game) {
	struct mCore* core = game->core;
	return core->platform(core) == mPLATFORM_GBA ? ((struct GBA*) core->board)->memory.hw.rtc.offset : 0;
}

/* Switches both off and on again, with the cable in. The clock of each begins as `clocks` says, and goes on with the
 * pictures. They outlive the cable. */
struct Cable* cable_open(struct Game* first, struct Game* second, const struct Clock* clocks) {
	struct Cable* cable = calloc(1, sizeof(*cable));
	if (!cable) {
		return NULL;
	}
	GBASIOLockstepCoordinatorInit(&cable->middle);
	for (int i = 0; i < 2; ++i) {
		struct Seat* seat = &cable->seats[i];
		struct mCore* core = (i ? second : first)->core;
		seat->game = i ? second : first;
		seat->other = (i ? first : second)->core;
		seat->number = i;
		seat->user.sleep = seat_sleep;
		seat->user.wake = seat_wake;
		seat->user.requestedId = seat_number;
		GBASIOLockstepDriverCreate(&seat->driver, &seat->user);
		GBASIOLockstepCoordinatorAttach(&cable->middle, &seat->driver);
		core->rtc.override = RTC_FAKE_EPOCH;
		core->rtc.value = clocks[i].computer;
		seat->ahead = clocks[i].ahead;
		core->setPeripheral(core, mPERIPH_GBA_LINK_PORT, &seat->driver.d);
		core->reset(core);
		((struct GBA*) core->board)->memory.hw.rtc.offset = clocks[i].late;
		seat->to = core->frameCounter(core);
	}
	return cable;
}

void cable_close(struct Cable* cable) {
	for (int i = 1; i >= 0; --i) {
		struct mCore* core = cable->seats[i].game->core;
		core->setPeripheral(core, mPERIPH_GBA_LINK_PORT, NULL);
		core->rtc.override = RTC_NO_OVERRIDE;
	}
	GBASIOLockstepCoordinatorDeinit(&cable->middle);
	free(cable);
}

/* One picture of both. One that is there stands until the other is too, unless that one waits for it: the one that leads on the
 * cable could get almost two pictures ahead. 0 when they do not get there, which no game should bring about. */
int cable_frame(struct Cable* cable, uint32_t first, uint32_t second) {
	for (int i = 0; i < 2; ++i) {
		struct mCore* core = cable->seats[i].game->core;
		core->setKeys(core, i ? second : first);
		++cable->seats[i].to;
	}
	/* Each turn is a few instructions at least; a picture has fewer than 300,000 cycles. */
	for (int turns = 0; turns < 2000000; ++turns) {
		bool there[2];
		bool ran = false;
		for (int i = 0; i < 2; ++i) {
			struct Seat* seat = &cable->seats[i];
			struct mCore* core = seat->game->core;
			there[i] = (int32_t) (core->frameCounter(core) - seat->to) >= 0;
		}
		if (there[0] && there[1]) {
			return 1;
		}
		for (int i = 0; i < 2; ++i) {
			struct Seat* seat = &cable->seats[i];
			if (!seat->sleeps && (!there[i] || cable->seats[1 - i].sleeps)) {
				clock_on_wall(&seat->ahead);
				seat->game->core->runLoop(seat->game->core);
				clock_on_wall(NULL);
				ran = true;
			}
		}
		if (!ran) {
			return 0;
		}
	}
	return 0;
}

static uint64_t mark(uint64_t so_far, const void* data, size_t size) {
	const uint8_t* at = data;
	for (size_t i = 0; i + sizeof(uint64_t) <= size; i += sizeof(uint64_t)) {
		uint64_t word;
		memcpy(&word, at + i, sizeof(word));
		so_far = (so_far ^ word) * 0x9E3779B97F4A7C15ULL;
		so_far ^= so_far >> 29;
	}
	return so_far;
}

/* A number for what both have in their memory. */
uint64_t cable_mark(struct Cable* cable) {
	uint64_t all = 1;
	for (int i = 0; i < 2; ++i) {
		struct mCore* core = cable->seats[i].game->core;
		const struct mCoreMemoryBlock* blocks;
		size_t count = core->listMemoryBlocks(core, &blocks);
		for (size_t n = 0; n < count; ++n) {
			/* Not the cartridge, which does not change. */
			if ((blocks[n].flags & mCORE_MEMORY_WRITE) && blocks[n].size <= 0x40000) {
				size_t size = 0;
				const void* data = core->getMemoryBlock(core, blocks[n].id, &size);
				if (data) {
					all = mark(all, data, size);
				}
			}
		}
	}
	return all;
}
