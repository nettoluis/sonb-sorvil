import 'package:drift/drift.dart';

import '../core/db/database.dart';
import 'local_writer.dart';

const defaultDailyGoal = 20;

class SettingsRepository {
  SettingsRepository(this.db, this.writer);

  final AppDatabase db;
  final LocalWriter writer;

  Stream<int> watchDailyGoal(String userId) =>
      (db.select(db.userSettings)..where((t) => t.id.equals(userId))).watchSingleOrNull().map(
        (r) => (r == null || r.deleted) ? defaultDailyGoal : r.dailyGoalPages,
      );

  Future<void> setDailyGoal(String userId, int pages) => writer.run((tx) async {
    await tx.putSettings(
      UserSettingsCompanion(
        id: Value(userId),
        dailyGoalPages: Value(pages.clamp(1, 10000)),
        deleted: const Value(false),
      ),
    );
  });
}
