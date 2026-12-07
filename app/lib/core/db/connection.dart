import 'package:drift_flutter/drift_flutter.dart';

import 'database.dart';

/// Opens the on-device database (app only; tests use `NativeDatabase.memory()`).
AppDatabase openAppDatabase() => AppDatabase(driftDatabase(name: 'sorvil'));
